//! The issue panel: an open issue's title, properties and description beside the list. Picks
//! and edits show at once and are sent through the engine; a refusal rolls them back.
use crate::keys::hint;
use std::collections::HashMap;

use crate::scale::px;
use domain::{
    DomainError, IssueId, IssueType, LabelId, MilestoneKind, Priority, ProjectId, SortKey,
    StatusCategory, TITLE_MAX, TimeEntryId, UserId, WorkflowStateId, issue_title,
};
use gpui_kit::{
    AnyElement, Bounds, BoxShadow, ClipboardItem, Div, Entity, FocusHandle, Focusable, FontWeight,
    ImageSource, Pixels, Resource, Rgba, Role, ScrollHandle, SharedString, Toggled, Window,
    component::{
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
        text::TextView,
    },
    div, point,
    prelude::*,
    relative, size,
};
use protocol::{ActivityField, Assignee, IssuePatch, Op, Set};
use uuid::Uuid;

use super::{
    ArchiveIssue, Layout, ToggleDone, Workspace, files, github, mine,
    picker::{Choice, Picker, PickerEvent, Value},
    planning::{self, Options},
    project_header::avatar_slots,
    sidebar::control,
    thread::{self, Thread},
    time, unsaved,
};
use crate::{icons::Icon, shell, spots, theme, ui, ui::tokens};

pub(super) struct Panel {
    pub(super) issue: IssueId,
    pub(super) scroll: ScrollHandle,
    title: Entity<InputState>,
    /// The title Loomis last put in the field; the field is edited while it differs.
    shown: String,
    description: Option<Editing>,
    /// One per `Property`, in its order: the current status chip, then the grid's fields.
    properties: [FocusHandle; 12],
    /// Sub-issue, attachment, status chip and label remove buttons, by id.
    sections: HashMap<Uuid, FocusHandle>,
    description_focus: FocusHandle,
    /// "Add a subtask and press Enter".
    subtask: Entity<InputState>,
    /// The Time card's "1:30".
    log: Entity<InputState>,
    /// The subtask boxes' Tab stops, by sub-issue.
    ticks: HashMap<IssueId, FocusHandle>,
    pub(super) thread: Thread,
}

struct Editing {
    editor: Entity<TextareaState>,
    /// Where focus goes back to after Ctrl+Enter or Esc.
    back: Option<FocusHandle>,
}

/// What an open picker changes.
#[derive(Clone)]
pub(super) enum Aim {
    /// These issues' status, priority, assignee, type or parent: one write each.
    Issues(Property, Vec<IssueId>),
    /// These issues' labels, milestone, due date or estimate, which also take typed values.
    Field(Property, Vec<IssueId>),
    Filter,
    Grouping,
    Order,
    /// Something of the chat.
    Chat(super::chat::Pick),
    /// Whose tasks in a project the page shows, or Invite.
    Team(ProjectId),
    /// A member's role in a project.
    ProjectMember(ProjectId, UserId),
    /// Reactions on a comment.
    Comment(domain::CommentId),
    /// Time logged by hand on an issue.
    /// Log time on the issue, on the day given unless the text names one.
    Log(IssueId, domain::Day),
    /// One of your time entries.
    Entry(TimeEntryId),
    /// The workspace currency.
    Currency,
    /// A project's start and target dates.
    Dates(ProjectId),
    /// Which of a project's milestones to date, then its target date.
    MilestoneFor,
    MilestoneTarget(domain::MilestoneId),
    /// Which tasks are in a milestone or release.
    Planned(domain::MilestoneId),
    /// Where the unfinished tasks of a release go as it goes out.
    Ship(domain::MilestoneId),
    /// A GitHub repo to connect to a project.
    Repo(ProjectId),
    /// What on GitHub to link to a task.
    LinkGit(IssueId),
    /// Which repo a new branch for a task goes in.
    NewBranch(IssueId),
    /// The workspace time zone.
    TimeZone,
    /// The hours in a company working day.
    DayHours,
    /// A new company day off, typed as its date and name.
    DayOff,
    /// The hours a week I agreed to.
    WeekHours,
    /// When my day usually starts and ends.
    UsualDay,
    /// Until when I am not to be disturbed.
    Quiet,
    /// Which template a new issue starts from, in a project.
    NewIssue(ProjectId),
    /// The template a repeat is for, in a project.
    RepeatTemplate(ProjectId),
    /// The interval of a repeat, in days.
    RepeatDays(domain::TemplateId),
    /// A sprint's name, goal or days.
    Sprint(super::sprints::change::Detail, domain::CycleId),
    /// A project's name, colour, lead or health.
    Project(ProjectId),
    /// The folder these documents and folders go to.
    Move(Vec<super::docs::Thing>),
    /// Which archived project to bring back.
    Restore,
}

pub(super) struct OpenPicker {
    pub(super) view: Entity<Picker>,
    aim: Aim,
    pub(super) back: Option<FocusHandle>,
    /// The control it opened from.
    at: Bounds<Pixels>,
}

impl OpenPicker {
    /// The picker under the control it opened from.
    pub(super) fn layer(&self, window: &Window, cx: &gpui_kit::App) -> impl IntoElement {
        let width = self.view.read(cx).width();
        spots::popup(self.at, width, self.view.clone(), window)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Property {
    Status,
    Priority,
    Assignee,
    Type,
    Labels,
    Parent,
    Milestone,
    Cycle,
    Due,
    Estimate,
    Start,
    Release,
}

/// Picker order.
pub(super) const PRIORITIES: [Priority; 5] = [
    Priority::None,
    Priority::Urgent,
    Priority::High,
    Priority::Medium,
    Priority::Low,
];

pub(super) const TYPES: [IssueType; 4] = [
    IssueType::Task,
    IssueType::Bug,
    IssueType::Feature,
    IssueType::Improvement,
];

pub(super) const fn priority_label(priority: Priority) -> &'static str {
    match priority {
        Priority::None => "No priority",
        Priority::Urgent => "Urgent",
        Priority::High => "High",
        Priority::Medium => "Medium",
        Priority::Low => "Low",
    }
}

pub(super) const fn type_label(kind: IssueType) -> &'static str {
    match kind {
        IssueType::Task => "Task",
        IssueType::Bug => "Bug",
        IssueType::Feature => "Feature",
        IssueType::Improvement => "Improvement",
    }
}

impl Workspace {
    /// Whether the panel is drawn: open on an issue that still belongs to the shown project.
    pub(super) fn panel_shown(&self) -> bool {
        self.panel.as_ref().is_some_and(|panel| {
            self.engine
                .model()
                .issue(panel.issue)
                .is_some_and(|issue| Some(issue.project) == self.selected)
        })
    }

    /// The issue S, P, A and E act on: the open one, else the focused row.
    pub(super) fn target(&self) -> Option<IssueId> {
        match &self.panel {
            Some(panel) if self.sheet_fits() => Some(panel.issue),
            _ => self.selection(),
        }
    }

    /// Opens `issue` in the panel on purpose (Enter, a click, Ctrl+K, a pin).
    pub(super) fn open_panel(
        &mut self,
        issue: IssueId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_menus(window, cx);
        // A task of My tasks opens in its project.
        if self.showing(mine::Kind::MyIssues) {
            return self.open_line(mine::Target::Issue(issue), window, cx);
        }
        self.show_panel(issue, window, cx);
    }

    /// Shows `issue` in the panel, opening it if needed.
    fn show_panel(&mut self, issue: IssueId, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .panel
            .as_ref()
            .is_some_and(|panel| panel.issue == issue)
        {
            return;
        }
        let Some(text) = self.engine.model().issue(issue).map(|i| i.title.clone()) else {
            return;
        };
        let news = self.engine.model().unread_about(issue);
        self.mark(&news, true, cx);
        // Leaving an issue keeps what was typed for it, as leaving the field would.
        self.save_title(window, cx);
        self.save_description(false, window, cx);
        let title = cx.new(|cx| InputState::new(window, cx).default_value(text.clone()));
        cx.subscribe_in(&title, window, |this, title, event, window, cx| {
            let ours = this
                .panel
                .as_ref()
                .is_some_and(|panel| panel.title == *title);
            if ours && matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                this.save_title(window, cx);
            }
        })
        .detach();
        let subtask =
            cx.new(|cx| InputState::new(window, cx).placeholder("Add a subtask and press Enter"));
        cx.subscribe_in(&subtask, window, |this, field, event, window, cx| {
            let ours = this
                .panel
                .as_ref()
                .is_some_and(|panel| panel.subtask == *field);
            if ours && matches!(event, InputEvent::PressEnter { .. }) {
                this.add_subtask(window, cx);
            }
        })
        .detach();
        let log = cx.new(|cx| InputState::new(window, cx).placeholder("1:30"));
        cx.subscribe_in(&log, window, |this, field, event, window, cx| {
            let ours = this.panel.as_ref().is_some_and(|panel| panel.log == *field);
            if ours && matches!(event, InputEvent::PressEnter { .. }) {
                this.log_typed(window, cx);
            }
        })
        .detach();
        let comment = self.comments.get(&issue).cloned().unwrap_or_default();
        self.panel = Some(Panel {
            issue,
            scroll: ScrollHandle::new(),
            title,
            shown: text,
            description: None,
            properties: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            description_focus: cx.focus_handle().tab_stop(true),
            subtask,
            ticks: HashMap::new(),
            log,
            sections: HashMap::new(),
            thread: Thread::new(comment, window, cx),
        });
        self.watch_thread(issue);
        cx.notify();
    }

    /// Adds what the subtask field holds as a sub-issue of the open issue, in its project's
    /// first to-do status, and empties the field for the next (`Main.dc.html:249`).
    fn add_subtask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = &self.panel else {
            return;
        };
        let (parent, field) = (panel.issue, panel.subtask.clone());
        let typed = field.read(cx).value().to_string();
        let title = match issue_title(&typed) {
            Ok(title) => title.to_owned(),
            Err(DomainError::TitleTooLong) => {
                self.show_toast(format!("Titles can be at most {TITLE_MAX} characters."), cx);
                return;
            }
            Err(_) => return,
        };
        // The parent's project, wherever the sheet was opened from.
        let start = {
            let model = self.engine.model();
            model
                .issue(parent)
                .filter(|issue| !issue.archived)
                .and_then(|issue| {
                    let mut states: Vec<_> = model
                        .states()
                        .filter(|s| s.project == issue.project)
                        .collect();
                    states.sort_by(|a, b| a.sort_key.cmp(&b.sort_key));
                    let order: Vec<_> = states.iter().map(|s| (s.id, s.category)).collect();
                    domain::start_state(&order).map(|state| (issue.project, state))
                })
        };
        let Some((project, state)) = start else {
            return;
        };
        // A refused write keeps what was typed.
        if !self.can_write(cx) {
            return;
        }
        let Some(sort_key) = self.end_of(project, state) else {
            return;
        };
        let id = IssueId::from_uuid(Uuid::now_v7());
        let made = Op::CreateIssue {
            id,
            project,
            title,
            description_md: String::new(),
            state,
            issue_type: IssueType::Task,
            priority: Priority::None,
            assignee: None,
            sort_key,
        };
        let parented = Op::UpdateIssue {
            id,
            patch: IssuePatch {
                parent: Some(Set::To(parent)),
                ..IssuePatch::default()
            },
        };
        // The parent is set only on an issue that was sent; neither step is undone (as New task).
        if self.mutate(made, cx) {
            self.mutate(parented, cx);
        }
        field.update(cx, |field, cx| field.set_value("", window, cx));
    }

    /// Logs the Time card's typed time on the open issue (`Main.dc.html:464`); with nothing
    /// typed, Log opens the Log time picker as Shift+T does.
    pub(super) fn log_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = &self.panel else {
            return;
        };
        let (issue, field) = (panel.issue, panel.log.clone());
        let typed = field.read(cx).value().trim().to_owned();
        let today = planning::today();
        if typed.is_empty() {
            self.log_time_on(issue, today, window, cx);
            return;
        }
        match domain::parse_worklog(&typed, today) {
            Ok(log) if log.minutes > 0 => {
                if self.log_time(issue, log, cx) {
                    field.update(cx, |field, cx| field.set_value("", window, cx));
                }
            }
            _ => self.show_toast("Use a time like 1:30, 1.5h or 45m.", cx),
        }
    }

    /// Closes the sheet, keeping what was typed in its title and description, as leaving them
    /// would (a click on Close or on the scrim; Esc reverts instead).
    pub(super) fn close_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_title(window, cx);
        self.save_description(false, window, cx);
        self.close_panel(window, cx);
    }

    /// Shows another project: an open panel or picker for an issue elsewhere closes, after
    /// keeping what was typed in it.
    pub(super) fn select_project(
        &mut self,
        project: ProjectId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Every screen closes, the timeline and triage too: a page picked in the sidebar is
        // what shows next.
        self.close_screens(window, cx);
        let changed = self.selected != Some(project);
        if changed {
            self.sidebar.reveal(project);
        }
        self.selected = Some(project);
        let elsewhere = |issue: IssueId, model: &client::Model| {
            model.issue(issue).is_none_or(|i| i.project != project)
        };
        if let Some(panel) = &self.panel
            && elsewhere(panel.issue, &self.engine.model())
        {
            self.save_title(window, cx);
            self.save_description(false, window, cx);
            self.panel = None;
            self.release_thread();
        }
        if let Some(picker) = &self.picker {
            let model = self.engine.model();
            let stale = match &picker.aim {
                Aim::Issues(_, ids) | Aim::Field(_, ids) => {
                    ids.iter().any(|id| elsewhere(*id, &model))
                }
                Aim::Log(id, _) | Aim::LinkGit(id) | Aim::NewBranch(id) => elsewhere(*id, &model),
                // The filter offers the old project's statuses.
                Aim::Filter
                | Aim::Grouping
                | Aim::Order
                | Aim::ProjectMember(..)
                | Aim::Comment(_)
                | Aim::Entry(_)
                | Aim::Dates(_)
                | Aim::MilestoneFor
                | Aim::MilestoneTarget(_)
                | Aim::Planned(_)
                | Aim::Ship(_)
                | Aim::Repo(_)
                | Aim::NewIssue(_)
                | Aim::RepeatTemplate(_)
                | Aim::RepeatDays(_)
                | Aim::Sprint(..)
                | Aim::Project(_)
                | Aim::Move(_)
                | Aim::Team(_) => true,
                Aim::Chat(_)
                | Aim::Currency
                | Aim::TimeZone
                | Aim::DayHours
                | Aim::DayOff
                | Aim::WeekHours
                | Aim::UsualDay
                | Aim::Quiet
                | Aim::Restore => false,
            };
            drop(model);
            if stale {
                self.picker = None;
            }
        }
        if changed {
            self.reset_view();
        }
        cx.notify();
    }

    /// The panel follows the keyboard selection while it is open.
    pub(super) fn follow_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A sheet left open behind My tasks stays on its issue.
        if self.sheet_fits()
            && let (Some(_), Some(active)) = (&self.panel, self.selection())
        {
            self.show_panel(active, window, cx);
        }
    }

    /// True if the panel was open; focus returns to its issue's row.
    pub(super) fn close_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(panel) = self.panel.take() else {
            return false;
        };
        self.release_thread();
        if self.screen_open() {
            self.focus.focus(window, cx);
        } else {
            self.focus_issue(panel.issue, window, cx);
        }
        cx.notify();
        true
    }

    /// Closes the panel when its issue is gone: deleted, or archived while archived issues hide.
    pub(super) fn drop_vanished_issue(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = &self.panel else {
            return;
        };
        let gone = self
            .engine
            .model()
            .issue(panel.issue)
            .is_none_or(|issue| issue.archived && !self.view.archived);
        if gone {
            if self.picker.as_ref().is_some_and(|picker| {
                matches!(&picker.aim, Aim::Issues(_, ids) | Aim::Field(_, ids) if ids.contains(&panel.issue))
                    || matches!(&picker.aim, Aim::Log(id, _) if *id == panel.issue)
            }) {
                self.picker = None;
            }
            self.panel = None;
            self.release_thread();
            self.show_toast("That issue was archived or deleted, so it was closed.", cx);
        }
    }

    fn save_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = &self.panel else {
            return;
        };
        let (issue, title) = (panel.issue, panel.title.clone());
        let typed = title.read(cx).value();
        // Untouched text is not an edit, even if someone else renamed the issue meanwhile.
        if typed == panel.shown {
            return;
        }
        let Some(current) = self.engine.model().issue(issue).map(|i| i.title.clone()) else {
            return;
        };
        let kept = match issue_title(&typed) {
            Ok(text) => {
                if text != current {
                    let patch = IssuePatch {
                        title: Some(text.to_owned()),
                        ..IssuePatch::default()
                    };
                    self.patch(issue, patch, cx);
                }
                text.to_owned()
            }
            Err(error) => {
                let reason = if error == DomainError::TitleTooLong {
                    format!("Titles can be at most {TITLE_MAX} characters. The old one is back.")
                } else {
                    "An issue needs a title. The old one is back.".to_owned()
                };
                self.show_toast(reason, cx);
                current
            }
        };
        self.show_title(kept, window, cx);
    }

    /// Puts `text` in the title field as the unedited title.
    fn show_title(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.panel else {
            return;
        };
        if panel.title.read(cx).value() != text {
            let value = text.clone();
            panel
                .title
                .update(cx, |title, cx| title.set_value(value, window, cx));
        }
        panel.shown = text;
    }

    /// True if the title had focus: Esc puts the saved title back and leaves the field.
    pub(super) fn revert_title(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(panel) = &self.panel else {
            return false;
        };
        if !panel.title.focus_handle(cx).is_focused(window) {
            return false;
        }
        let issue = panel.issue;
        let current = self.engine.model().issue(issue).map(|i| i.title.clone());
        if let Some(current) = current {
            self.show_title(current, window, cx);
        }
        self.focus_issue(issue, window, cx);
        true
    }

    fn patch(&mut self, id: IssueId, patch: IssuePatch, cx: &mut Context<Self>) {
        self.edit(vec![Op::UpdateIssue { id, patch }], cx);
    }

    pub(super) fn open_picker(
        &mut self,
        property: Property,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ids = self.targets();
        if !ids.is_empty() {
            self.open_picker_on(ids, property, window, cx);
        }
    }

    /// What S, P, A and the like change: the open issue, else the issues picked with X, else
    /// the selected one.
    pub(super) fn targets(&self) -> Vec<IssueId> {
        let sheet = self.panel.is_some() && self.sheet_fits();
        let batch = !sheet && self.shown_layout() == Some(Layout::List);
        if batch && !self.list.chosen.is_empty() {
            self.list.chosen.clone()
        } else {
            self.target().into_iter().collect()
        }
    }

    /// A picker for `property` of `ids`; it shows the first issue's value.
    pub(super) fn open_picker_on(
        &mut self,
        ids: Vec<IssueId>,
        property: Property,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(&first) = ids.first() else {
            return;
        };
        let Some(options) = self.planning_options(first, property).or_else(|| {
            let (title, choices, current) = self.choices(first, property)?;
            Some(Options {
                title,
                choices,
                current: Some(current),
                checked: None,
                typed: None,
            })
        }) else {
            return;
        };
        let aim = match property {
            Property::Labels
            | Property::Milestone
            | Property::Release
            | Property::Cycle
            | Property::Start
            | Property::Due
            | Property::Estimate => Aim::Field(property, ids),
            Property::Status
            | Property::Priority
            | Property::Assignee
            | Property::Type
            | Property::Parent => Aim::Issues(property, ids),
        };
        let slots = avatar_slots(&self.engine.model());
        let kind = match property {
            Property::Milestone => Some(MilestoneKind::Goal),
            Property::Release => Some(MilestoneKind::Release),
            _ => None,
        };
        let plan = kind.map(|kind| self.plan_dates(first, kind));
        let dated = (self.engine.model().issue(first)).and_then(|issue| match property {
            Property::Due => Some((issue.due, Some(issue.due_minute))),
            Property::Start => Some((issue.start, None)),
            _ => None,
        });
        self.show_picker(aim, window, cx, |window, cx| {
            let Options {
                title,
                choices,
                current,
                checked,
                typed,
            } = options;
            let mut picker = Picker::new(title, choices, current, window, cx);
            if let Some(checked) = checked {
                picker = picker.multi(checked);
            }
            if let Some(typed) = typed {
                picker = picker.typed(typed);
            }
            if property == Property::Assignee {
                picker = picker.faces(slots);
            }
            if let Some(plan) = plan {
                picker = picker.planned(current, plan);
            }
            match dated {
                Some((chosen, Some(minute))) => {
                    picker = picker
                        .dated(chosen, Value::Due, cx)
                        .timed(minute, window, cx);
                }
                Some((chosen, None)) => picker = picker.dated(chosen, Value::Start, cx),
                None => {}
            }
            picker
        });
    }

    /// Opens `build`'s picker for `aim`, replacing any open one.
    pub(super) fn show_picker(
        &mut self,
        aim: Aim,
        window: &mut Window,
        cx: &mut Context<Self>,
        build: impl FnOnce(&mut Window, &mut Context<Picker>) -> Picker,
    ) {
        self.close_menus(window, cx);
        // A picker replacing another sends focus back where the first one came from.
        let (back, at) = match self.picker.take() {
            Some(open) => (open.back, open.at),
            None => (window.focused(cx), self.popup_spot(&aim, window, cx)),
        };
        let view = cx.new(|cx| build(window, cx));
        cx.subscribe_in(&view, window, |this, view, event, window, cx| {
            if this.picker.as_ref().is_none_or(|open| open.view != *view) {
                return;
            }
            match event {
                PickerEvent::Picked(value) => this.picked(*value, window, cx),
                PickerEvent::Kept(value) => {
                    if let Some(Aim::Field(_, ids)) = this.picker.as_ref().map(|open| &open.aim) {
                        let ids = ids.clone();
                        this.pick_all(&ids, *value, cx);
                    }
                }
                PickerEvent::Typed(text) => this.typed(text, window, cx),
                PickerEvent::ClickedAway => {
                    this.close_picker(window, cx);
                }
            }
        })
        .detach();
        self.picker = Some(OpenPicker {
            view,
            aim,
            back,
            at,
        });
        cx.notify();
    }

    /// The selected row or card, for the keys that work while neither has focus.
    pub(super) fn active_row(&self) -> Option<&FocusHandle> {
        match self.shown_layout()? {
            Layout::List => self.list.active_focus(),
            Layout::Board => self.board.active_focus(),
        }
    }

    /// Where the picker for `aim` opens: at the control that was pressed; from the keyboard, at
    /// the field or button that shows what it changes, else at the focused or selected row.
    fn popup_spot(&self, aim: &Aim, window: &Window, cx: &gpui_kit::App) -> Bounds<Pixels> {
        let shown = || match aim {
            Aim::Field(property, _) | Aim::Issues(property, _) => {
                spots::held(&self.panel.as_ref()?.properties[*property as usize])
            }
            Aim::Grouping => spots::named("group").or_else(|| spots::named("filter")),
            Aim::Filter | Aim::Order => spots::named("filter"),
            Aim::Dates(_) => self.reports.as_ref()?.dates_spot(),
            Aim::Quiet => spots::named("own-picture"),
            Aim::Project(id) if self.selected == Some(*id) => spots::named("project-name"),
            _ => None,
        };
        spots::pressed(window)
            .or_else(shown)
            .or_else(|| spots::held(&window.focused(cx)?))
            .or_else(|| spots::held(self.active_row()?))
            .unwrap_or_else(|| {
                // Nothing on the page shows it: the page's top right corner, under its header.
                let page = spots::named("page").unwrap_or_default();
                let corner = point(page.right() - px(28.), page.top() + px(90.));
                Bounds::new(corner, size(px(0.), px(0.)))
            })
    }

    fn picked(&mut self, value: Value, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &self.picker else {
            return;
        };
        match &open.aim {
            Aim::Issues(_, ids) | Aim::Field(_, ids) => {
                let ids = ids.clone();
                if let Value::OpenPlan(kind) = value {
                    self.close_picker(window, cx);
                    if let Some(&first) = ids.first() {
                        self.show_plan(first, kind, window, cx);
                    }
                    return;
                }
                // Labels toggle, so their picker stays open for the next one.
                if let Value::Label(label) = value {
                    return self.toggle_label(&ids, label, cx);
                }
                self.pick_all(&ids, value, cx);
            }
            // The filter stays open so several options can be toggled in a row.
            Aim::Filter => return self.toggle_filter(value, cx),
            Aim::Chat(pick) => return self.chat_picked(*pick, value, window, cx),
            Aim::Grouping | Aim::Order => self.set_arrangement(value, cx),
            Aim::TimeZone => self.set_time_zone(value, cx),
            Aim::DayHours => self.set_day_hours(value, cx),
            Aim::WeekHours => self.set_week_hours(value, cx),
            Aim::UsualDay => self.set_usual_day(value, cx),
            Aim::Quiet => self.quiet_picked(value, cx),
            Aim::ProjectMember(project, user) => {
                let (project, user) = (*project, *user);
                self.set_person_project_role(project, user, value, window, cx);
            }
            Aim::Comment(comment) => {
                let comment = *comment;
                self.toggle_reaction(comment, value, cx);
            }
            Aim::Log(issue, day) => {
                if let Value::Minutes(minutes) = value {
                    let issue = *issue;
                    self.logged_preset(issue, *day, minutes, cx);
                }
            }
            Aim::Entry(id) => {
                let id = *id;
                if value == Value::RemoveEntry {
                    self.delete_entry(id, window, cx);
                } else if let Value::EntryBillable(billable) = value {
                    self.bill_entries([id], billable, cx);
                }
            }
            Aim::Planned(id) => return self.planned_task_picked(*id, value, cx),
            Aim::Ship(id) => self.ship_picked(*id, value, cx),
            Aim::Move(things) => {
                if let Value::Folder(into) = value {
                    let things = things.clone();
                    self.move_docs(&things, into, cx);
                }
            }
            Aim::LinkGit(issue) => self.git_picked(*issue, value, cx),
            Aim::NewBranch(issue) => {
                if let Value::Repo(repo) = value {
                    self.make_branch(*issue, repo, cx);
                }
            }
            Aim::MilestoneFor | Aim::MilestoneTarget(_) => {
                if self.milestone_picked(value, window, cx) {
                    return;
                }
            }
            Aim::NewIssue(project) => {
                let project = *project;
                match value {
                    Value::Template(template) => {
                        self.make_issue_from_template(project, template, cx);
                    }
                    Value::NewIssue => {
                        self.close_picker(window, cx);
                        self.open_new_issue("", None, window, cx);
                        return;
                    }
                    _ => {}
                }
            }
            Aim::RepeatTemplate(project) => {
                if let Value::Template(template) = value {
                    let project = *project;
                    return self.open_repeat_days(project, template, window, cx);
                }
            }
            Aim::Team(project) => return self.team_picked(*project, value, window, cx),
            Aim::Project(id) => return self.project_picked(Some(*id), value, window, cx),
            Aim::Restore => return self.project_picked(None, value, window, cx),
            Aim::Currency
            | Aim::DayOff
            | Aim::Dates(_)
            | Aim::Repo(_)
            | Aim::RepeatDays(_)
            | Aim::Sprint(..) => {}
        }
        self.close_picker(window, cx);
    }

    /// Mark done or Reopen (`domain::done_toggle`); a toast says so when there is nowhere to go.
    pub(super) fn toggle_done(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.target() {
            self.toggle_done_of(id, cx);
        }
    }

    /// Moves `id` to its first done status, or back to work when it is done.
    pub(super) fn toggle_done_of(&mut self, id: IssueId, cx: &mut Context<Self>) {
        if let Some(op) = self.done_op(id, cx) {
            self.edit(vec![op], cx);
        }
    }

    /// The op that does so; `None`, saying why, when there is no status to go to.
    pub(super) fn done_op(&mut self, id: IssueId, cx: &mut Context<Self>) -> Option<Op> {
        let state = {
            let model = self.engine.model();
            let issue = model.issue(id)?;
            let mut states: Vec<_> = model
                .states()
                .filter(|s| s.project == issue.project)
                .collect();
            states.sort_by(|a, b| a.sort_key.cmp(&b.sort_key));
            let states: Vec<_> = states.iter().map(|s| (s.id, s.category)).collect();
            domain::done_toggle(&states, issue.state)
        };
        if state.is_none() {
            self.show_toast("This project has no status to move it to.", cx);
        }
        self.pick_op(id, Value::State(state?))
    }

    /// Gives every issue in `ids` `value`, as one undo step.
    fn pick_all(&mut self, ids: &[IssueId], value: Value, cx: &mut Context<Self>) {
        if let &[id] = ids
            && self.run_dates(id, value, cx)
        {
            return;
        }
        let ops: Vec<Op> = ids
            .iter()
            .filter_map(|id| self.pick_op(*id, value))
            .collect();
        let count = ops.len();
        // A batch edit is easy to miss on screen, so it gets a toast with Undo.
        if let Some(step) = self.edit(ops, cx)
            && count > 1
        {
            self.show_undo(format!("Changed {count} issues."), step, cx);
        }
    }

    /// A pick in the milestone-date pickers; true when it opened the date picker next.
    fn milestone_picked(
        &mut self,
        value: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let dating = match self.picker.as_ref().map(|open| &open.aim) {
            Some(Aim::MilestoneTarget(id)) => Some(*id),
            _ => None,
        };
        match (dating, value) {
            (None, Value::Milestone(Some(id))) => {
                self.open_milestone_target(id, window, cx);
                true
            }
            // The date presets carry the day as a due date.
            (Some(id), Value::Due(target)) => {
                self.set_milestone_target(id, target, cx);
                false
            }
            _ => false,
        }
    }

    /// The picker's typed option: a new label or milestone, a date or a number of points.
    fn typed(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(aim) = self.picker.as_ref().map(|open| open.aim.clone()) else {
            return;
        };
        match aim {
            Aim::Field(property, ids) => self.typed_property(property, &ids, text, cx),
            Aim::Log(issue, day) => self.typed_worklog(issue, day, text, cx),
            Aim::Entry(id) => self.typed_entry(id, text, cx),
            Aim::DayOff => self.typed_day_off(text, cx),
            Aim::WeekHours => self.typed_week_hours(text, cx),
            Aim::UsualDay => self.typed_usual_day(text, cx),
            Aim::Quiet => self.quiet_typed(text, cx),
            Aim::Currency => self.typed_currency(text, window, cx),
            Aim::MilestoneTarget(id) => {
                if let Ok(day) = text.parse() {
                    self.set_milestone_target(id, Some(day), cx);
                }
            }
            Aim::Dates(project) => self.typed_dates(project, text, cx),
            Aim::Repo(project) => self.typed_repo(project, text, cx),
            Aim::LinkGit(issue) => self.typed_git(issue, text, cx),
            Aim::RepeatDays(template) => self.typed_repeat_days(template, text, cx),
            Aim::Sprint(detail, id) => self.typed_sprint(detail, id, text, cx),
            Aim::Project(project) => self.typed_project_name(project, text, cx),
            Aim::NewIssue(_) => {
                self.close_picker(window, cx);
                self.open_new_issue(text, None, window, cx);
                return;
            }
            Aim::Chat(pick) => {
                self.close_picker(window, cx);
                return self.chat_typed(pick, text, window, cx);
            }
            _ => return,
        }
        self.close_picker(window, cx);
    }

    /// `text` as the new `property` of issues `ids`.
    fn typed_property(
        &mut self,
        property: Property,
        ids: &[IssueId],
        text: &str,
        cx: &mut Context<Self>,
    ) {
        match property {
            Property::Labels => self.create_label(ids, text, cx),
            Property::Milestone => self.create_milestone(ids, MilestoneKind::Goal, text, cx),
            Property::Release => self.create_milestone(ids, MilestoneKind::Release, text, cx),
            Property::Cycle => self.create_cycle(ids, text, cx),
            Property::Start => {
                if let Ok(day) = text.parse() {
                    self.pick_all(ids, Value::Start(Some(day)), cx);
                }
            }
            Property::Due => {
                if let Ok(day) = text.parse() {
                    self.pick_all(ids, Value::Due(Some(day)), cx);
                }
            }
            Property::Estimate => {
                if let Ok(points) = text.parse() {
                    self.pick_all(ids, Value::Estimate(Some(points)), cx);
                }
            }
            Property::Status
            | Property::Priority
            | Property::Assignee
            | Property::Type
            | Property::Parent => {}
        }
    }

    /// The picker's title, options and current value for `property` of issue `id`.
    fn choices(
        &self,
        id: IssueId,
        property: Property,
    ) -> Option<(&'static str, Vec<Choice>, Value)> {
        let model = self.engine.model();
        let issue = model.issue(id)?;
        let fixed = |names: &[(Value, &'static str)]| -> Vec<Choice> {
            names
                .iter()
                .map(|(value, name)| Choice {
                    label: (*name).into(),
                    value: *value,
                    icon: None,
                    detail: None,
                })
                .collect()
        };
        Some(match property {
            Property::Status => {
                let mut states: Vec<_> = model
                    .states()
                    .filter(|s| s.project == issue.project)
                    .collect();
                states.sort_by(|a, b| a.sort_key.cmp(&b.sort_key));
                let choices = states
                    .iter()
                    .map(|state| Choice {
                        label: state.name.clone().into(),
                        value: Value::State(state.id),
                        icon: Some(theme::StatusLook::of(state)),
                        detail: None,
                    })
                    .collect();
                ("Status", choices, Value::State(issue.state))
            }
            Property::Priority => {
                let names = PRIORITIES.map(|p| (Value::Priority(p), priority_label(p)));
                ("Priority", fixed(&names), Value::Priority(issue.priority))
            }
            Property::Type => {
                let names = TYPES.map(|kind| (Value::Type(kind), type_label(kind)));
                ("Type", fixed(&names), Value::Type(issue.issue_type))
            }
            Property::Assignee => {
                // Only people who may open the project can be given its tasks.
                let mut members: Vec<_> = model.readers(model.project(issue.project)?).collect();
                members.sort_by(|a, b| a.name.cmp(&b.name));
                let mut choices = fixed(&[(Value::Assignee(None), "Nobody")]);
                choices.extend(members.iter().map(|member| Choice {
                    label: member.name.clone().into(),
                    value: Value::Assignee(Some(member.user)),
                    icon: None,
                    detail: None,
                }));
                ("Assignee", choices, Value::Assignee(issue.assignee))
            }
            Property::Labels
            | Property::Parent
            | Property::Milestone
            | Property::Release
            | Property::Cycle
            | Property::Start
            | Property::Due
            | Property::Estimate => return None,
        })
    }

    /// True if a picker was open; focus goes back where it was.
    pub(super) fn close_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(picker) = self.picker.take() else {
            return false;
        };
        self.refocus(picker.back, window, cx);
        cx.notify();
        true
    }

    /// The op that gives `id` `value`; `None` when it has it already.
    #[expect(clippy::too_many_lines, reason = "one line for each thing to pick")]
    pub(super) fn pick_op(&self, id: IssueId, value: Value) -> Option<Op> {
        let model = self.engine.model();
        let issue = model.issue(id)?;
        let patch = |patch: IssuePatch| Op::UpdateIssue { id, patch };
        // ponytail: a batch moved to one status shares a sort key; ties order by id.
        let op = match value {
            Value::State(state) if state != issue.state => {
                // A new status puts the issue at the bottom of that group.
                let last = model
                    .issues()
                    .filter(|i| i.state == state && !i.archived)
                    .map(|i| &i.sort_key)
                    .max();
                let sort_key = SortKey::between(last, None).ok()?;
                Op::MoveIssue {
                    id,
                    state,
                    sort_key,
                }
            }
            Value::Priority(priority) if priority != issue.priority => patch(IssuePatch {
                priority: Some(priority),
                ..IssuePatch::default()
            }),
            Value::Assignee(user) if user != issue.assignee => patch(IssuePatch {
                assignee: Some(user.map_or(Assignee::Nobody, Assignee::User)),
                ..IssuePatch::default()
            }),
            Value::Type(kind) if kind != issue.issue_type => patch(IssuePatch {
                issue_type: Some(kind),
                ..IssuePatch::default()
            }),
            Value::Parent(parent) if parent != issue.parent => patch(IssuePatch {
                parent: Some(Set::from_option(parent)),
                ..IssuePatch::default()
            }),
            Value::Milestone(milestone) if milestone != issue.milestone => patch(IssuePatch {
                milestone: Some(Set::from_option(milestone)),
                ..IssuePatch::default()
            }),
            Value::Release(release) if release != issue.release => patch(IssuePatch {
                release: Some(Set::from_option(release)),
                ..IssuePatch::default()
            }),
            Value::Cycle(cycle) if cycle != issue.cycle => patch(IssuePatch {
                cycle: Some(Set::from_option(cycle)),
                ..IssuePatch::default()
            }),
            Value::Start(start) if start != issue.start => patch(IssuePatch {
                start: Some(Set::from_option(start)),
                ..IssuePatch::default()
            }),
            Value::Due(due) if due != issue.due => patch(IssuePatch {
                due: Some(Set::from_option(due)),
                ..IssuePatch::default()
            }),
            Value::DueTime(minute) if minute != issue.due_minute => patch(IssuePatch {
                due: minute
                    .filter(|_| issue.due.is_none())
                    .map(|minute| Set::To(planning::next_day_at(minute))),
                due_minute: Some(Set::from_option(minute)),
                ..IssuePatch::default()
            }),
            Value::Estimate(points) if points != issue.estimate => patch(IssuePatch {
                estimate: Some(Set::from_option(points)),
                ..IssuePatch::default()
            }),
            Value::State(_)
            | Value::Priority(_)
            | Value::Assignee(_)
            | Value::Type(_)
            | Value::Grouping(_)
            | Value::Order(_)
            | Value::ProjectRole(_)
            | Value::Reaction(_)
            | Value::Label(_)
            | Value::Parent(_)
            | Value::Milestone(_)
            | Value::Release(_)
            | Value::Cycle(_)
            | Value::Start(_)
            | Value::Due(_)
            | Value::DueTime(_)
            | Value::Estimate(_)
            | Value::Minutes(_)
            | Value::UsualDay(_)
            | Value::Quiet(_)
            | Value::EntryBillable(_)
            | Value::RemoveEntry
            | Value::Zone(_)
            | Value::Template(_)
            | Value::NewIssue
            | Value::Color(_)
            | Value::Health(_)
            | Value::Project(_)
            | Value::Channel(_)
            | Value::Shelf(_)
            | Value::OpenPlan(_)
            | Value::Folder(_)
            | Value::Repo(_)
            | Value::Git(_)
            | Value::Invite => return None,
        };
        Some(op)
    }

    pub(super) fn edit_description(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.target() else {
            return;
        };
        self.open_panel(id, window, cx);
        let Some(text) = self
            .engine
            .model()
            .issue(id)
            .map(|i| i.description_md.clone())
        else {
            return;
        };
        let back = window.focused(cx);
        let editor = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(4, 16)
                .default_value(text)
        });
        editor.update(cx, |editor, cx| editor.focus(window, cx));
        cx.subscribe_in(&editor, window, |this, editor, event, window, cx| {
            let ours = this
                .panel
                .as_ref()
                .and_then(|panel| panel.description.as_ref())
                .is_some_and(|editing| editing.editor == *editor);
            match event {
                InputEvent::PressEnter {
                    secondary: true, ..
                } if ours => this.save_description(true, window, cx),
                // The question whether to discard it takes the keyboard, too.
                InputEvent::Blur if ours && this.confirming.is_none() => {
                    this.save_description(false, window, cx);
                }
                _ => {}
            }
        })
        .detach();
        if let Some(panel) = &mut self.panel {
            panel.description = Some(Editing { editor, back });
        }
        cx.notify();
    }

    /// Saves the open description editor; `refocus` after Ctrl+Enter, not when focus left.
    fn save_description(&mut self, refocus: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.panel else {
            return;
        };
        let Some(editing) = panel.description.take() else {
            return;
        };
        let issue = panel.issue;
        let text = editing.editor.read(cx).value().trim_end().to_owned();
        if refocus {
            self.refocus(editing.back, window, cx);
        }
        let unchanged = self
            .engine
            .model()
            .issue(issue)
            .is_none_or(|i| i.description_md == text);
        if !unchanged {
            let patch = IssuePatch {
                description_md: Some(text),
                ..IssuePatch::default()
            };
            self.patch(issue, patch, cx);
        }
        cx.notify();
    }

    /// True if the description was being edited: Esc throws the edit away, and asks first when
    /// something was changed.
    pub(super) fn cancel_description(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((issue, editing)) = (self.panel.as_ref())
            .and_then(|panel| Some((panel.issue, panel.description.as_ref()?)))
        else {
            return false;
        };
        let text = editing.editor.read(cx).value();
        let changed =
            (self.engine.model().issue(issue)).is_some_and(|issue| *issue.description_md != *text);
        if changed {
            let yes = Self::drop_description;
            unsaved::ask("your changes to the description", yes, window, cx);
        } else {
            self.drop_description(window, cx);
        }
        true
    }

    fn drop_description(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editing = self
            .panel
            .as_mut()
            .and_then(|panel| panel.description.take());
        if let Some(editing) = editing {
            self.refocus(editing.back, window, cx);
        }
        cx.notify();
    }

    pub(super) fn refocus(
        &self,
        back: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        back.unwrap_or_else(|| self.focus.clone()).focus(window, cx);
    }
}

pub(super) fn render(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let p = theme::palette(cx);
    let selected = this.selected;
    let steps = !this.screen_open();
    let page = tokens::page(p.mode);
    let said = this.mention_said(window, cx);
    let open = this.panel.as_ref()?.issue;
    let linked = super::timeline::linked_tasks(this, open, &p, cx);
    let files = files::section(this, open, &p, cx);
    let git = github::Development::of(this, this.engine.model().issue(open)?);
    let panel = this.panel.as_mut()?;
    let model = this.engine.model();
    let issue = model.issue(panel.issue)?;
    if Some(issue.project) != selected {
        return None;
    }
    let number = planning::issue_key(&model, issue);
    // A new title from the model replaces the field unless it holds an unsaved edit; that
    // edit is saved when the user leaves the field and wins (last writer per field).
    if issue.title != panel.shown && panel.title.read(cx).value() == panel.shown {
        panel.shown.clone_from(&issue.title);
        let title = issue.title.clone();
        panel
            .title
            .update(cx, |input, cx| input.set_value(title, window, cx));
    }
    let category = model
        .states()
        .find(|s| s.id == issue.state)
        .map(|s| s.category);
    let quick = quick_states(&model, issue);
    let grid = Grid::of(&model, issue);
    let subtasks = Subtasks::of(&model, issue);
    let time = time::section(&model, issue);
    let description = issue.description_md.clone();
    let thread_view = thread::view(&model, issue, &panel.thread, said.as_ref());
    let region = format!("{number} {} details", issue.title);
    let project = model.project(issue.project).map_or_else(
        || (String::new(), p.accent),
        |project| (project.name.clone(), theme::hex(&project.color, p.accent)),
    );
    let meta = created(&model, issue);
    let done = category == Some(StatusCategory::Done);
    let viewers = viewer_faces(&model, issue.id);
    let issue_id = issue.id;
    drop(model);
    let title = title_field(&panel.title, window, &p, cx);
    let chips = quick_chips(
        issue_id,
        quick,
        &panel.properties[0],
        &mut panel.sections,
        &p,
        cx,
    );
    let grid = grid.render(&panel.properties, &mut panel.sections, &p, cx);
    let description = description_view(
        panel.description.as_ref(),
        &panel.description_focus,
        description,
        &p,
        cx,
    );
    let subtasks = subtasks.render(
        &panel.subtask,
        &mut panel.sections,
        &mut panel.ticks,
        &p,
        cx,
    );
    let time = time::render_section(time, &panel.log, &mut panel.sections, &p, cx);
    let git = git.render(&mut panel.sections, &p, cx);
    if panel.thread.pushed(&thread_view, window, cx) {
        panel.scroll.scroll_to_bottom();
    }
    let thread = thread::render(&mut panel.thread, thread_view, window, &p, cx);
    Some(
        files::takes_files(sheet(region, &page), open, &page, cx)
            .child(header(&number, project, steps, &viewers, &p, cx))
            .child(
                body()
                    .track_scroll(&panel.scroll)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(title)
                            .child(chips),
                    )
                    .child(grid)
                    .child(description_section(description, &p))
                    .child(subtasks)
                    .children(linked)
                    .child(files)
                    .child(git)
                    .child(time)
                    .child(thread),
            )
            .child(footer(meta, done, &p))
            .into_any_element(),
    )
}

/// The sheet's scrolling body: 18 px down, 20 px across, 20 px between sections
/// (`Main.dc.html:213`).
fn body() -> gpui_kit::Stateful<Div> {
    div()
        .id("panel-body")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .pt(px(18.))
        .px(px(20.))
        .pb(px(24.))
        .flex()
        .flex_col()
        .gap(px(20.))
}

/// The sheet: 540 px of card against the right edge, lifted off the page by its shadow
/// (`Main.dc.html:201`).
fn sheet(region: String, page: &tokens::PageColors) -> gpui_kit::Stateful<Div> {
    div()
        .id("panel")
        .role(Role::Dialog)
        .aria_label(region)
        .w(px(540.))
        .max_w_full()
        .h_full()
        .flex()
        .flex_col()
        .bg(page.card)
        .shadow(vec![
            BoxShadow::new(px(-24.), px(0.), page.sheet_sh.into()).blur_radius(px(48.)),
        ])
        // Clicks on the sheet stay on it; the scrim behind takes the rest.
        .occlude()
}

/// "Created by Asha Gurung on Nov 28" (`Main.dc.html:295`). Until the issue's history loads,
/// the day comes from its id, which holds the time it was made.
fn created(model: &client::Model, issue: &protocol::IssueRow) -> String {
    let history = model.history(issue.id);
    let made = history.and_then(|history| {
        history
            .activity
            .iter()
            .find(|row| row.field == ActivityField::Created)
    });
    let Some(ms) = made.map(|row| row.at_ms).or_else(|| made_ms(issue.id)) else {
        return String::new();
    };
    let day = planning::date_text(planning::day_at(ms), planning::today());
    match made
        .and_then(|row| row.actor)
        .and_then(|user| model.member(user))
    {
        Some(member) => format!("Created by {} on {day}", member.name),
        None => format!("Created on {day}"),
    }
}

/// When a `UUIDv7` id was made, in milliseconds since 1970.
fn made_ms(id: IssueId) -> Option<i64> {
    let (seconds, nanos) = id.as_uuid().get_timestamp()?.to_unix();
    Some(i64::try_from(seconds).ok()? * 1000 + i64::from(nanos / 1_000_000))
}

/// Who else has the issue open.
fn viewer_faces(model: &client::Model, issue: IssueId) -> Vec<(String, Option<ui::Face>)> {
    let viewers = model.viewers(issue);
    if viewers.is_empty() {
        return Vec::new();
    }
    let slots = avatar_slots(model);
    viewers
        .into_iter()
        .map(|user| {
            let name = model
                .member(user)
                .map_or_else(|| "Someone".to_owned(), |m| m.name.clone());
            (name, slots.get(&user).copied())
        })
        .collect()
}

/// The sheet's header: where the issue lives and its key, who else has it open, then Previous,
/// Next, Copy and Close (`Main.dc.html:204-213`).
fn header(
    number: &str,
    project: (String, Rgba),
    steps: bool,
    viewers: &[(String, Option<ui::Face>)],
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let page = tokens::page(p.mode);
    let button = |id: &'static str, label: &'static str, glyph, size| {
        ui::icon_button_sized(id, label, glyph, size, p)
            .debug_selector(move || id.to_owned())
            // Each has its key, so Tab goes from the issue straight to its title.
            .tab_stop(false)
    };
    let key = number.to_owned();
    div()
        .h(px(52.))
        .flex_none()
        .pl(px(18.))
        .pr(px(10.))
        .flex()
        .items_center()
        .gap(px(6.))
        .border_b_1()
        .border_color(page.b1)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(13.))
                .text_color(page.mu)
                .child(div().flex_none().size(px(8.)).rounded_full().bg(project.1))
                .child(div().min_w_0().truncate().child(project.0))
                .child(ui::icon(Icon::Chevron, 12., page.mu))
                .child(
                    div()
                        .flex_none()
                        .font_family(theme::MONO)
                        .font_features(theme::tabular())
                        .text_color(page.tx2)
                        .child(number.to_owned()),
                ),
        )
        .children(viewing(viewers, p))
        // J and K step issues only on the board and the list.
        .when(steps, |row| {
            row.child(button("panel-prev", "Previous task, K", Icon::ChevronUp, 16.)
                .on_click(cx.listener(|this, _, window, cx| this.step(-1, 0, window, cx))),)
            .child(button("panel-next", "Next task, J", Icon::ChevronDown, 16.)
                .on_click(cx.listener(|this, _, window, cx| this.step(1, 0, window, cx))),)
        })
        .child(
            button("panel-copy", "Copy task ID", Icon::Link, 15.).on_click(cx.listener(
                move |this, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(key.clone()));
                    this.show_toast(format!("{key} copied"), cx);
                },
            )),
        )
        .child(div().w(px(1.)).h(px(18.)).mx(px(4.)).bg(page.b2))
        .child(
            button("panel-close", "Close, Esc", Icon::X, 16.).on_click(cx.listener(
                |this, _, window, cx| {
                    this.close_sheet(window, cx);
                },
            )),
        )
}

/// The sheet's footer: who made the issue and when, then Delete and Mark done or Reopen
/// (`Main.dc.html:294-298`).
fn footer(meta: String, done: bool, p: &theme::Palette) -> Div {
    let page = tokens::page(p.mode);
    let label = if done { "Reopen" } else { "Mark done" };
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(8.))
        .py(px(12.))
        .pl(px(20.))
        .pr(px(16.))
        .border_t_1()
        .border_color(page.b1)
        .bg(page.card)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(12.))
                .text_color(page.mu)
                .child(meta),
        )
        .child(
            ui::sheet_button("panel-archive", "Delete", false, p)
                .accessibility_label(hint("Delete, Ctrl+Delete"))
                .text_color(page.bad_fg)
                .child(ui::words("Delete"))
                .on_click(|_, window, cx| window.dispatch_action(Box::new(ArchiveIssue), cx)),
        )
        .child(
            ui::sheet_button("panel-done", label, true, p)
                .accessibility_label(format!("{label}, {}", crate::keys::label("shift-d")))
                .px(px(14.))
                .gap(px(6.))
                .child(ui::icon(Icon::MarkDone, 13., page.onpri))
                .child(ui::words(label))
                .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleDone), cx)),
        )
}

/// Who else has this issue open: up to three initials, the rest as "+N".
fn viewing(names: &[(String, Option<ui::Face>)], p: &theme::Palette) -> Option<impl IntoElement> {
    let label = match names {
        [] => return None,
        [(one, _)] => format!("{one} is viewing"),
        [(first, _), rest @ ..] => format!("{first} and {} more are viewing", rest.len()),
    };
    let more = names.len().saturating_sub(3);
    Some(
        div()
            .id("viewers")
            .role(Role::Label)
            .aria_label(label)
            .font_family(theme::FONT)
            .flex()
            .gap_1()
            .children(
                names
                    .iter()
                    .take(3)
                    .map(|(name, face)| ui::avatar(name, *face, 22., p)),
            )
            .when(more > 0, |row| {
                row.child(div().text_size(px(11.)).child(format!("+{more}")))
            }),
    )
}

/// The editor while editing, else the rendered Markdown (a button: click or E edits).
fn description_view(
    editing: Option<&Editing>,
    focus: &FocusHandle,
    text: String,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    if let Some(editing) = editing {
        return div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                text_box(div(), p).border_color(tokens::FOCUS_RING).child(
                    Textarea::new(&editing.editor)
                        .aria_label("Description")
                        .appearance(false),
                ),
            )
            .into_any_element();
    }
    let shown = if text.trim().is_empty() {
        div()
            .text_color(tokens::page(p.mode).mu2)
            .child("Add a description…")
            .into_any_element()
    } else {
        TextView::markdown("description-text", text)
            // Never fetch what a description points at: a `\\host\x.png` path would make Windows
            // connect to that host and offer the user's credentials. Attachments come signed later.
            .image_source(|_| ImageSource::Resource(Resource::Embedded(SharedString::default())))
            .selectable(true)
            .on_link_click(|url, _, _, cx| {
                if shell::browsable(url) {
                    cx.open_url(url);
                }
            })
            .into_any_element()
    };
    let edge = tokens::page(p.mode).b4;
    text_box(
        control("description", Role::Button, "Description", focus, p),
        p,
    )
    .aria_keyshortcuts("E")
    .aria_description("Saves when you leave it. Esc while editing puts the old text back.")
    .debug_selector(|| "description".to_owned())
    .hover(move |field| field.border_color(edge))
    .on_click(cx.listener(|this, _, window, cx| this.edit_description(window, cx)))
    .child(shown)
    .into_any_element()
}

/// The title, as the design's borderless 20 px field: its edge shows only while it is being
/// edited (`Main.dc.html:216`).
fn title_field(
    title: &Entity<InputState>,
    window: &Window,
    p: &theme::Palette,
    cx: &gpui_kit::App,
) -> Div {
    let page = tokens::page(p.mode);
    let editing = Focusable::focus_handle(title.read(cx), cx).is_focused(window);
    div()
        .debug_selector(|| "sheet-title".to_owned())
        .ml(px(-8.))
        .child(
            Styled::h(
                Input::new(title).aria_label("Title").appearance(false),
                px(40.),
            )
            .w_full()
            .px(px(8.))
            .rounded(px(8.))
            .border_1()
            .border_color(if editing {
                tokens::FOCUS_RING
            } else {
                page.card.opacity(0.)
            })
            .text_size(px(20.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(page.tx),
        )
}

/// The statuses the sheet offers as chips: to do, in progress and done ones, in board order
/// (`Main.dc.html:218`, the design's four). Backlog and Canceled stay in the S picker.
fn quick_states(
    model: &client::Model,
    issue: &protocol::IssueRow,
) -> Vec<(WorkflowStateId, SharedString, theme::StatusLook, bool)> {
    let mut states: Vec<_> = model
        .states()
        .filter(|s| s.project == issue.project)
        .filter(|s| {
            matches!(
                s.category,
                StatusCategory::Todo | StatusCategory::InProgress | StatusCategory::Done
            )
        })
        .collect();
    states.sort_by(|a, b| a.sort_key.cmp(&b.sort_key));
    states
        .into_iter()
        .map(|s| {
            let look = theme::StatusLook::of(s);
            (s.id, s.name.clone().into(), look, s.id == issue.state)
        })
        .collect()
}

/// One chip per status: the current one filled in its pill colours, the others outlined; a
/// click moves the task there (`Main.dc.html:218`).
fn quick_chips(
    issue: IssueId,
    states: Vec<(WorkflowStateId, SharedString, theme::StatusLook, bool)>,
    current: &FocusHandle,
    focus: &mut HashMap<Uuid, FocusHandle>,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    div()
        .flex()
        .flex_wrap()
        .gap(px(6.))
        .children(states.into_iter().map(|(state, name, look, on)| {
            let (fill, ink) = page.status_pills[look.slot()];
            let (edge, fill, ink) = if on {
                (fill.opacity(0.), fill, ink)
            } else {
                (page.b2, fill.opacity(0.), page.tx3)
            };
            // The current chip holds the Status slot; the others are kept by state.
            let handle = if on {
                current.clone()
            } else {
                focus
                    .entry(state.as_uuid())
                    .or_insert_with(|| cx.focus_handle().tab_stop(true))
                    .clone()
            };
            control(
                SharedString::from(format!("quick-{}", state.as_uuid())),
                Role::Button,
                format!("Status {name}"),
                &handle,
                p,
            )
            .debug_selector({
                let name = name.clone();
                move || format!("quick-{name}")
            })
            .aria_toggled(Toggled::from(on))
            .h(px(28.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded_full()
            .border_color(edge)
            .bg(fill)
            .text_color(ink)
            .text_size(px(12.5))
            .font_weight(FontWeight::MEDIUM)
            .when(!on, |chip| {
                chip.on_click(cx.listener(move |this, _, _, cx| {
                    this.pick_all(&[issue], Value::State(state), cx);
                }))
            })
            .child(
                div()
                    .flex_none()
                    .size(px(7.))
                    .rounded_full()
                    .bg(look.colour(p)),
            )
            .child(name)
        }))
}

/// What the sheet's grid shows (`Main.dc.html:222-235`).
struct Grid {
    issue: IssueId,
    /// Name and avatar slot.
    assignee: Option<(SharedString, ui::Face)>,
    priority: Priority,
    /// The date, how far off it is, and whether that is late.
    start: Option<String>,
    due: Option<(String, String, bool)>,
    estimate: Option<u16>,
    sprint: String,
    milestone: String,
    release: String,
    labels: Vec<(LabelId, SharedString)>,
    percent: u8,
    /// Type unless Task, and Parent once set: the design has no rows for them.
    extra: Vec<(Property, &'static str, String)>,
}

impl Grid {
    fn of(model: &client::Model, issue: &protocol::IssueRow) -> Self {
        let today = planning::today();
        let categories: HashMap<_, _> = model.states().map(|s| (s.id, s.category)).collect();
        let own = categories.get(&issue.state).copied();
        let closed = matches!(own, Some(StatusCategory::Done | StatusCategory::Canceled));
        let slots = super::project_header::avatar_slots(model);
        let assignee = issue.assignee.map(|user| {
            let name = model
                .member(user)
                .map_or_else(|| "Former member".to_owned(), |m| m.name.clone());
            (
                SharedString::from(name),
                slots.get(&user).copied().unwrap_or_default(),
            )
        });
        let due = issue.due.map(|day| {
            let at = (day, issue.due_minute);
            let (note, late) = planning::due_note(at, planning::day_and_minute(), closed);
            let text = match issue.due_minute {
                Some(_) => planning::due_text(at, today),
                None => planning::long_date(day),
            };
            (text, note, late)
        });
        let sprint = issue
            .cycle
            .and_then(|id| model.cycle(id))
            .filter(|cycle| !cycle.archived)
            .map_or_else(|| "Backlog".to_owned(), planning::sprint_text);
        let labels = issue
            .labels
            .iter()
            .filter_map(|id| model.label(*id))
            .map(|label| (label.id, label.name.clone().into()))
            .collect();
        // As its card counts it (UX-06 D9).
        let subs = super::board::sub_issues(model, Some(issue.project), &categories)
            .get(&issue.id)
            .copied()
            .unwrap_or_default();
        let planned = |id: Option<domain::MilestoneId>, none: &str| {
            id.and_then(|id| model.milestone(id))
                .filter(|planned| !planned.archived)
                .map_or_else(|| none.to_owned(), |planned| planned.name.clone())
        };
        let mut extra = Vec::new();
        if issue.issue_type != IssueType::Task {
            extra.push((
                Property::Type,
                "Type",
                type_label(issue.issue_type).to_owned(),
            ));
        }
        if let Some(parent) = issue.parent.and_then(|id| model.issue(id)) {
            let text = format!("{} {}", planning::issue_key(model, parent), parent.title);
            extra.push((Property::Parent, "Parent", text));
        }
        Self {
            issue: issue.id,
            assignee,
            priority: issue.priority,
            start: issue.start.map(planning::long_date),
            due,
            estimate: issue.estimate,
            sprint,
            milestone: planned(issue.milestone, "No milestone"),
            release: planned(issue.release, "No release"),
            labels,
            percent: domain::task_percent(subs, own),
            extra,
        }
    }

    fn render(
        self,
        focus: &[FocusHandle; 12],
        sections: &mut HashMap<Uuid, FocusHandle>,
        p: &theme::Palette,
        cx: &mut Context<Workspace>,
    ) -> Div {
        let page = tokens::page(p.mode);
        let who: SharedString = self
            .assignee
            .as_ref()
            .map_or_else(|| "Nobody".into(), |(name, _)| name.clone());
        let face = self
            .assignee
            .as_ref()
            .map(|(name, slot)| ui::avatar(name, Some(*slot), 22., p).into_any_element());
        let assignee =
            select(Property::Assignee, "Assignee", who, face, &focus[2], p, cx).pl(px(8.));
        let flag = crate::components::priority::flag("sheet-priority", self.priority, 14., p.mode)
            .map(IntoElement::into_any_element);
        let label = priority_label(self.priority).into();
        let priority = select(
            Property::Priority,
            "Priority",
            label,
            flag,
            &focus[1],
            p,
            cx,
        )
        .pl(px(12.));
        let sprint = select(
            Property::Cycle,
            "Sprint",
            self.sprint.into(),
            None,
            &focus[7],
            p,
            cx,
        );
        let mut planned = |property: Property, name, value: String, icon| {
            let lead = ui::icon(icon, 14., page.mu).into_any_element();
            // The focus slots follow `Property`'s order.
            let focus = &focus[property as usize];
            select(property, name, value.into(), Some(lead), focus, p, cx)
        };
        let milestone = planned(
            Property::Milestone,
            "Milestone",
            self.milestone,
            Icon::Milestone,
        );
        let release = planned(Property::Release, "Release", self.release, Icon::Release);
        let extra: Vec<_> = self
            .extra
            .into_iter()
            .map(|(property, name, value)| {
                // The focus slots follow `Property`'s order.
                let at = property as usize;
                let value = select(property, name, value.into(), None, &focus[at], p, cx);
                grid_row(name, value, &page)
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .text_size(px(13.))
            .child(grid_row("Assignee", assignee, &page))
            .child(grid_row("Priority", priority, &page))
            .child(grid_row(
                "Start date",
                start_field(self.start, &focus[10], p, cx),
                &page,
            ))
            .child(grid_row(
                "Due date",
                due_field(self.due, &focus[8], p, cx),
                &page,
            ))
            .child(grid_row(
                "Estimate",
                estimate_field(self.estimate, &focus[9], p, cx),
                &page,
            ))
            .child(grid_row("Sprint", sprint, &page))
            .child(grid_row("Milestone", milestone, &page))
            .child(grid_row("Release", release, &page))
            .children(extra)
            .child(grid_row(
                "Labels",
                label_chips(self.issue, self.labels, &focus[4], sections, p, cx),
                &page,
            ))
            .child(grid_row("Progress", progress_bar(self.percent, p), &page))
    }
}

/// A `select` lookalike: the value, after an optional lead, with a chevron; a click opens the
/// property's picker (`Main.dc.html:224-233`).
fn select(
    property: Property,
    name: &'static str,
    value: SharedString,
    lead: Option<AnyElement>,
    focus: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<Div> {
    field(
        SharedString::from(format!("property-{name}")),
        format!("{name}: {value}"),
        focus,
        p,
    )
    .w_full()
    .on_click(opens(property, cx))
    .children(lead)
    .child(div().flex_1().min_w_0().truncate().child(value))
    .child(ui::icon(Icon::ChevronDown, 14., tokens::page(p.mode).mu))
}

/// The day work starts, as wide as the due date below it.
fn start_field(
    start: Option<String>,
    focus: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let text = start.unwrap_or_else(|| "No start date".to_owned());
    div().flex().child(
        field(
            "property-Start date",
            format!("Start date: {text}"),
            focus,
            p,
        )
        .w(px(170.))
        .on_click(opens(Property::Start, cx))
        .child(div().flex_1().truncate().child(text))
        .child(ui::icon(Icon::Due, 14., tokens::page(p.mode).mu)),
    )
}

/// The due date in a 170 px field, then how far off it is, red once late (`Main.dc.html:227`).
fn due_field(
    due: Option<(String, String, bool)>,
    focus: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let text = due
        .as_ref()
        .map_or_else(|| "No due date".to_owned(), |(text, ..)| text.clone());
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(
            field("property-Due date", format!("Due date: {text}"), focus, p)
                .w(px(170.))
                .on_click(opens(Property::Due, cx))
                .child(div().flex_1().truncate().child(text))
                .child(ui::icon(Icon::Due, 14., page.mu)),
        )
        .children(due.map(|(_, note, late)| {
            div()
                .text_size(px(12.))
                .text_color(if late { page.late } else { page.mu })
                .child(note)
        }))
}

/// The estimate in an 80 px field, then "points" (`Main.dc.html:229`).
fn estimate_field(
    estimate: Option<u16>,
    focus: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let points = estimate.map_or_else(String::new, |n| n.to_string());
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(
            field(
                "property-Estimate",
                if points.is_empty() {
                    "Estimate: No estimate".to_owned()
                } else {
                    format!("Estimate: {points} points")
                },
                focus,
                p,
            )
            .w(px(80.))
            .on_click(opens(Property::Estimate, cx))
            .font_family(theme::MONO)
            .font_features(theme::tabular())
            .child(points),
        )
        .child(
            div()
                .text_size(px(12.5))
                .text_color(page.mu)
                .child("points"),
        )
}

/// Progress as a 4 px bar and its percentage. The design's slider sets it by hand; here it is
/// derived from the work (UX-06 D9), so it only shows.
fn progress_bar(percent: u8, p: &theme::Palette) -> gpui_kit::Stateful<Div> {
    let page = tokens::page(p.mode);
    div()
        .id("sheet-progress")
        .role(Role::ProgressIndicator)
        .aria_label(format!("Progress, {percent}%"))
        .w_full()
        .h(px(34.))
        .flex()
        .items_center()
        .gap(px(12.))
        .child(
            div()
                .flex_1()
                .h(px(4.))
                .rounded(px(2.))
                .bg(page.track)
                .overflow_hidden()
                .child(
                    div()
                        .h_full()
                        .w(relative(f32::from(percent) / 100.))
                        .bg(p.accent),
                ),
        )
        .child(
            div()
                .w(px(40.))
                .flex()
                .justify_end()
                .font_family(theme::MONO)
                .font_features(theme::tabular())
                .text_size(px(12.5))
                .text_color(page.tx2)
                .child(format!("{percent}%")),
        )
}

/// A click that opens `property`'s picker.
fn opens(
    property: Property,
    cx: &mut Context<Workspace>,
) -> impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static {
    cx.listener(move |this, _: &gpui_kit::ClickEvent, window, cx| {
        this.open_picker(property, window, cx);
    })
}

/// One row of the grid: the name in a 112 px column, then the value (`Main.dc.html:222`).
fn grid_row(name: &'static str, value: impl IntoElement, page: &tokens::PageColors) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .child(
            div()
                .w(px(112.))
                .flex_none()
                .text_color(page.mu)
                .child(name),
        )
        .child(div().flex_1().min_w_0().flex().child(value))
}

/// A `.fld` lookalike: 34 px, 10 px across, 8 px round, a `b2` edge on `card` that darkens under
/// the pointer (`Main.dc.html:24-25`). A click opens the property's picker.
fn field(
    id: impl Into<SharedString>,
    label: String,
    focus: &FocusHandle,
    p: &theme::Palette,
) -> gpui_kit::Stateful<Div> {
    let page = tokens::page(p.mode);
    let edge = page.b4;
    let id = id.into();
    let selector = id.to_string();
    control(id, Role::Button, label, focus, p)
        .debug_selector(move || selector.clone())
        .h(px(34.))
        .px(px(10.))
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded(px(8.))
        .border_color(page.b2)
        .bg(page.card)
        .text_color(page.tx)
        .hover(move |field| field.border_color(edge))
}

/// The labels as pills, each with its remove button, then "+ Add label", which opens the labels
/// picker (`Main.dc.html:234`).
fn label_chips(
    issue: IssueId,
    labels: Vec<(LabelId, SharedString)>,
    focus: &FocusHandle,
    removers: &mut HashMap<Uuid, FocusHandle>,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let hov = page.hov;
    div()
        .min_h(px(34.))
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(6.))
        .children(labels.into_iter().map(|(label, name)| {
            div()
                .h(px(24.))
                .pl(px(9.))
                .pr(px(4.))
                .flex()
                .items_center()
                .gap(px(4.))
                .rounded_full()
                .bg(page.seg)
                .border_1()
                .border_color(page.b1)
                .text_size(px(12.))
                .text_color(page.tx2)
                .child(name.clone())
                .child(
                    control(
                        SharedString::from(format!("remove-{}", label.as_uuid())),
                        Role::Button,
                        format!("Remove label {name}"),
                        &removers
                            .entry(label.as_uuid())
                            .or_insert_with(|| cx.focus_handle().tab_stop(true))
                            .clone(),
                        p,
                    )
                    .size(px(18.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(move |button| button.bg(hov))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_label(&[issue], label, cx);
                    }))
                    .child(ui::icon(Icon::RemoveLabel, 10., page.mu)),
                )
        }))
        .child(
            control("property-Labels", Role::Button, "Add label", focus, p)
                .h(px(26.))
                .w(px(110.))
                .px(px(6.))
                .flex()
                .items_center()
                .text_size(px(12.5))
                .text_color(page.mu2)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_picker(Property::Labels, window, cx);
                }))
                .child("+ Add label"),
        )
}

/// The description under its heading. It saves when it loses focus, so the heading says so
/// (`Main.dc.html:239-242`).
fn description_section(body: AnyElement, p: &theme::Palette) -> Div {
    let page = tokens::page(p.mode);
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .flex()
                .items_center()
                .child(section_title("Description", &page).flex_1())
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(page.mu)
                        .child("Saved automatically"),
                ),
        )
        .child(body)
}

/// A section's 13 px semibold heading (`Main.dc.html:240`).
fn section_title(name: &'static str, page: &tokens::PageColors) -> gpui_kit::Stateful<Div> {
    div()
        .id(name)
        .role(Role::Heading)
        .aria_label(name)
        .text_size(px(13.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(page.tx)
        .child(name)
}

/// The issue's sub-issues as the sheet's subtasks (UX-06 D12, `Main.dc.html:243-251`), counted
/// as its card counts them.
pub(super) struct Subtasks {
    rows: Vec<Subtask>,
    /// The parent is archived: it takes no new subtasks.
    closed: bool,
    done: u32,
    counted: u32,
}

struct Subtask {
    id: IssueId,
    /// Key and title: the row's name for the keyboard and for tests.
    label: SharedString,
    title: SharedString,
    done: bool,
}

impl Subtasks {
    fn of(model: &client::Model, issue: &protocol::IssueRow) -> Self {
        let categories: HashMap<_, _> = model.states().map(|s| (s.id, s.category)).collect();
        // Counted as the card counts them (`board::sub_issues`).
        let (done, counted) = super::board::sub_issues(model, Some(issue.project), &categories)
            .get(&issue.id)
            .copied()
            .unwrap_or_default();
        let rows = model
            .sub_issues(issue.id)
            .into_iter()
            .filter(|sub| sub.project == issue.project && !sub.archived && !sub.triage)
            .map(|sub| {
                let category = categories.get(&sub.state).copied();
                Subtask {
                    id: sub.id,
                    label: format!("{} {}", planning::issue_key(model, sub), sub.title).into(),
                    title: sub.title.clone().into(),
                    done: category == Some(StatusCategory::Done),
                }
            })
            .collect();
        Self {
            rows,
            closed: issue.archived,
            done,
            counted,
        }
    }

    /// "1 of 3", a green bar, then a ticked row per sub-issue and the field that adds one.
    fn render(
        self,
        field: &Entity<InputState>,
        focus: &mut HashMap<Uuid, FocusHandle>,
        ticks: &mut HashMap<IssueId, FocusHandle>,
        p: &theme::Palette,
        cx: &mut Context<Workspace>,
    ) -> Div {
        let page = tokens::page(p.mode);
        let share = f32::from(domain::progress_percent(self.done, self.counted)) / 100.;
        let live: std::collections::HashSet<IssueId> = self.rows.iter().map(|sub| sub.id).collect();
        ticks.retain(|id, _| live.contains(id));
        let rows: Vec<_> = self
            .rows
            .into_iter()
            .map(|sub| subtask_row(sub, focus, ticks, p, cx))
            .collect();
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(section_title("Subtasks", &page))
                    .child(
                        div()
                            .id("subtask-count")
                            .role(Role::Label)
                            .aria_label(format!("{} of {} subtasks done", self.done, self.counted))
                            .font_family(theme::MONO)
                            .font_features(theme::tabular())
                            .text_size(px(12.))
                            .text_color(page.mu)
                            .child(format!("{} of {}", self.done, self.counted)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .h(px(4.))
                            .rounded(px(2.))
                            .bg(page.track)
                            .overflow_hidden()
                            .child(div().h_full().w(relative(share)).bg(tokens::SUBTASKS_BAR)),
                    ),
            )
            .child(
                div()
                    .id("subtasks")
                    .role(Role::List)
                    .aria_label("Subtasks")
                    .p(px(4.))
                    .flex()
                    .flex_col()
                    .border_1()
                    .border_color(page.b1)
                    .rounded(px(12.))
                    .children(rows)
                    .when(!self.closed, |list| list.child(add_row(field, &page))),
            )
    }
}

/// "+ Add a subtask and press Enter" (`Main.dc.html:249`).
fn add_row(field: &Entity<InputState>, page: &tokens::PageColors) -> Div {
    div()
        .min_h(px(36.))
        .px(px(8.))
        .flex()
        .items_center()
        .gap(px(10.))
        .child(ui::icon(Icon::PlusSmall, 15., page.mu2))
        .child(
            div()
                .flex_1()
                .debug_selector(|| "subtask-new".to_owned())
                .child(
                    Input::new(field)
                        .aria_label("Add subtask")
                        .appearance(false)
                        .h(px(30.))
                        .text_size(px(13.))
                        .text_color(page.tx),
                ),
        )
}

/// One subtask: its box ticks it done or reopens it; its title opens it in the sheet.
fn subtask_row(
    sub: Subtask,
    focus: &mut HashMap<Uuid, FocusHandle>,
    ticks: &mut HashMap<IssueId, FocusHandle>,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let id = sub.id;
    let tick = ticks
        .entry(id)
        .or_insert_with(|| cx.focus_handle().tab_stop(true))
        .clone();
    let open = focus
        .entry(id.as_uuid())
        .or_insert_with(|| cx.focus_handle().tab_stop(true))
        .clone();
    let edge = if sub.done { page.check_on } else { page.b4 };
    div()
        .min_h(px(36.))
        .px(px(8.))
        .flex()
        .items_center()
        .gap(px(10.))
        .rounded(px(8.))
        .child(
            control(
                SharedString::from(format!("tick-{id}")),
                Role::CheckBox,
                sub.label.clone(),
                &tick,
                p,
            )
            .debug_selector({
                let label = sub.label.clone();
                move || format!("tick-{label}")
            })
            .aria_toggled(Toggled::from(sub.done))
            .flex_none()
            .size(px(17.))
            .rounded(px(5.))
            .border(px(1.5))
            .border_color(edge)
            .when(sub.done, |boxed| boxed.bg(edge))
            .flex()
            .items_center()
            .justify_center()
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_done_of(id, cx)))
            .when(sub.done, |boxed| {
                boxed.child(ui::icon(Icon::Tick, 10., tokens::WHITE))
            }),
        )
        .child(
            control(
                SharedString::from(format!("sub-{id}")),
                Role::Button,
                sub.label.clone(),
                &open,
                p,
            )
            .debug_selector({
                let label = sub.label.clone();
                move || format!("sub-{label}")
            })
            .flex_1()
            .min_w_0()
            .text_size(px(13.))
            .text_color(if sub.done { page.mu } else { page.tx })
            .when(sub.done, Styled::line_through)
            .on_click(cx.listener(move |this, _, window, cx| this.open_panel(id, window, cx)))
            .child(div().truncate().child(sub.title)),
        )
}

/// The description's field: 96 px at least, 10 by 12 px inside, 13 px text at 1.55
/// (`Main.dc.html:241`).
fn text_box<E: Styled>(element: E, p: &theme::Palette) -> E {
    let page = tokens::page(p.mode);
    element
        .min_h(px(96.))
        .py(px(10.))
        .px(px(12.))
        .rounded(px(8.))
        .border_1()
        .border_color(page.b2)
        .bg(page.card)
        .text_size(px(13.))
        .line_height(relative(1.55))
        .text_color(page.tx)
}
