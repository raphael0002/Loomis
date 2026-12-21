//! The issue panel: an open issue's title, properties and description beside the list. Picks
//! and edits show at once and are sent through the engine; a refusal rolls them back.
use std::collections::HashMap;

use crate::scale::px;
use domain::{
    DomainError, IssueId, IssueType, Priority, ProjectId, SortKey, StatusCategory, TITLE_MAX,
    TimeEntryId, UserId, issue_title,
};
use gpui_kit::{
    AnyElement, BoxShadow, ClipboardItem, Div, Entity, FocusHandle, Focusable, FontWeight,
    ImageSource, Resource, Rgba, Role, SharedString, Window,
    component::{
        Sizable as _,
        button::ButtonVariants as _,
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
        menu::DropdownMenu as _,
        text::TextView,
    },
    div,
    prelude::*,
};
use protocol::{ActivityField, Assignee, BudgetKind, IssuePatch, Op, Set};
use uuid::Uuid;

use super::{
    ArchiveIssue, Layout, PickCycle, PickEstimate, PickMilestone, PickParent, ToggleDone,
    Workspace, github,
    picker::{Choice, Picker, PickerEvent, Value},
    planning::{self, Options},
    sidebar::control,
    thread::{self, Thread},
    time,
};
use crate::{icons::Icon, shell, theme, ui, ui::tokens};

pub(super) struct Panel {
    pub(super) issue: IssueId,
    title: Entity<InputState>,
    /// The title Loomis last put in the field; the field is edited while it differs.
    shown: String,
    description: Option<Editing>,
    /// One per row of `properties`.
    properties: [FocusHandle; 10],
    /// Sub-issue and attachment buttons, by row id.
    sections: HashMap<Uuid, FocusHandle>,
    description_focus: FocusHandle,
    pub(super) thread: Thread,
}

struct Editing {
    editor: Entity<TextareaState>,
    /// Where focus goes back to after Ctrl+Enter or Esc.
    back: Option<FocusHandle>,
}

/// What an open picker changes.
pub(super) enum Aim {
    /// These issues' status, priority, assignee or type: one write each.
    Issues(Vec<IssueId>),
    /// These issues' labels, milestone, due date or estimate, which also take typed values.
    Field(Property, Vec<IssueId>),
    Filter,
    Grouping,
    Order,
    /// A member's workspace role.
    Member(UserId),
    /// A member's role in a project.
    ProjectMember(ProjectId, UserId),
    /// Reactions on a comment.
    Comment(domain::CommentId),
    /// Time logged by hand on an issue.
    /// Log time on the issue, on the day given unless the text names one.
    Log(IssueId, domain::Day),
    /// One of your time entries.
    Entry(TimeEntryId),
    /// A project's hours or money budget.
    Budget(ProjectId, BudgetKind),
    /// Whom a new rate is for, in a project.
    RateFor(ProjectId),
    /// The amount of a new rate for someone.
    Rate(ProjectId, UserId),
    /// The workspace currency.
    Currency,
    /// A project's start and target dates.
    Dates(ProjectId),
    /// Which of a project's milestones to date, then its target date.
    MilestoneFor,
    MilestoneTarget(domain::MilestoneId),
    /// A GitHub repo to connect to a project.
    Repo(ProjectId),
    /// The workspace time zone.
    TimeZone,
    /// A new expense's amount, category and note.
    Expense(ProjectId),
    /// How a project bills.
    Billing(ProjectId),
    /// The fee of a fixed-fee project.
    Fee(ProjectId),
    /// Which template a new issue starts from, in a project.
    NewIssue(ProjectId),
    /// The template a repeat is for, in a project.
    RepeatTemplate(ProjectId),
    /// The interval of a repeat, in days.
    RepeatDays(domain::TemplateId),
    /// The starting role of an invite.
    InviteRole,
}

pub(super) struct OpenPicker {
    view: Entity<Picker>,
    aim: Aim,
    pub(super) back: Option<FocusHandle>,
}

impl OpenPicker {
    pub(super) fn view(&self) -> Entity<Picker> {
        self.view.clone()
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
        if self.screen_open() {
            return None;
        }
        self.panel
            .as_ref()
            .map(|panel| panel.issue)
            .or(self.selection())
    }

    /// Opens `issue` in the panel on purpose (Enter, a click, Ctrl+K, a pin).
    pub(super) fn open_panel(
        &mut self,
        issue: IssueId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
        self.panel = Some(Panel {
            issue,
            title,
            shown: text,
            description: None,
            properties: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            description_focus: cx.focus_handle().tab_stop(true),
            sections: HashMap::new(),
            thread: Thread::new(window, cx),
        });
        self.engine.open_thread(Some(issue));
        cx.notify();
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
            self.engine.open_thread(None);
        }
        if let Some(picker) = &self.picker {
            let model = self.engine.model();
            let stale = match &picker.aim {
                Aim::Issues(ids) | Aim::Field(_, ids) => {
                    ids.iter().any(|id| elsewhere(*id, &model))
                }
                Aim::Log(id, _) => elsewhere(*id, &model),
                // The filter offers the old project's statuses.
                Aim::Filter
                | Aim::Grouping
                | Aim::Order
                | Aim::ProjectMember(..)
                | Aim::Comment(_)
                | Aim::Entry(_)
                | Aim::Budget(..)
                | Aim::RateFor(_)
                | Aim::Rate(..)
                | Aim::Dates(_)
                | Aim::MilestoneFor
                | Aim::MilestoneTarget(_)
                | Aim::Repo(_)
                | Aim::Expense(_)
                | Aim::Billing(_)
                | Aim::Fee(_)
                | Aim::NewIssue(_)
                | Aim::RepeatTemplate(_)
                | Aim::RepeatDays(_)
                | Aim::InviteRole => true,
                Aim::Member(_) | Aim::Currency | Aim::TimeZone => false,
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
        if let (Some(_), Some(active)) = (&self.panel, self.selection()) {
            self.show_panel(active, window, cx);
        }
    }

    /// True if the panel was open; focus returns to its issue's row.
    pub(super) fn close_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(panel) = self.panel.take() else {
            return false;
        };
        self.engine.open_thread(None);
        self.focus_issue(panel.issue, window, cx);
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
                matches!(&picker.aim, Aim::Issues(ids) | Aim::Field(_, ids) if ids.contains(&panel.issue))
                    || matches!(&picker.aim, Aim::Log(id, _) if *id == panel.issue)
            }) {
                self.picker = None;
            }
            self.panel = None;
            self.engine.open_thread(None);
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
        let batch = self.panel.is_none() && self.layout == Layout::List;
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
            | Property::Cycle
            | Property::Due
            | Property::Estimate => Aim::Field(property, ids),
            Property::Status
            | Property::Priority
            | Property::Assignee
            | Property::Type
            | Property::Parent => Aim::Issues(ids),
        };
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
        // A picker replacing another sends focus back where the first one came from.
        let back = match self.picker.take() {
            Some(open) => open.back,
            None => window.focused(cx),
        };
        let view = cx.new(|cx| build(window, cx));
        cx.subscribe_in(&view, window, |this, view, event, window, cx| {
            if this.picker.as_ref().is_none_or(|open| open.view != *view) {
                return;
            }
            match event {
                PickerEvent::Picked(value) => this.picked(*value, window, cx),
                PickerEvent::Typed(text) => this.typed(text, window, cx),
                PickerEvent::ClickedAway => {
                    this.picker = None;
                    cx.notify();
                }
            }
        })
        .detach();
        self.picker = Some(OpenPicker { view, aim, back });
        cx.notify();
    }

    fn picked(&mut self, value: Value, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &self.picker else {
            return;
        };
        match &open.aim {
            Aim::Issues(ids) | Aim::Field(_, ids) => {
                let ids = ids.clone();
                // Labels toggle, so their picker stays open for the next one.
                if let Value::Label(label) = value {
                    return self.toggle_label(&ids, label, cx);
                }
                self.pick_all(&ids, value, cx);
            }
            // The filter stays open so several options can be toggled in a row.
            Aim::Filter => return self.toggle_filter(value, cx),
            Aim::Grouping | Aim::Order => self.set_arrangement(value, cx),
            Aim::Member(user) => {
                let user = *user;
                self.set_person_role(user, value, cx);
            }
            Aim::TimeZone => self.set_time_zone(value, cx),
            Aim::ProjectMember(project, user) => {
                let (project, user) = (*project, *user);
                self.set_person_project_role(project, user, value, cx);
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
                if value == Value::RemoveEntry {
                    let id = *id;
                    self.change_entry(id, None, cx);
                }
            }
            Aim::Budget(project, kind) => {
                if value == Value::ClearBudget {
                    let (project, kind) = (*project, *kind);
                    self.set_budget(project, kind, None, cx);
                }
            }
            Aim::MilestoneFor | Aim::MilestoneTarget(_) => {
                if self.milestone_picked(value, window, cx) {
                    return;
                }
            }
            Aim::RateFor(project) => {
                if let Value::Assignee(Some(user)) = value {
                    let project = *project;
                    return self.open_rate(project, user, window, cx);
                }
            }
            Aim::Billing(project) => {
                if let Value::Billing(billing) = value {
                    let project = *project;
                    if billing == protocol::Billing::FixedFee {
                        return self.billing_chosen(project, billing, window, cx);
                    }
                    self.billing_chosen(project, billing, window, cx);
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
            Aim::InviteRole => {
                if let Value::Role(role) = value {
                    self.set_invite_role(role);
                }
            }
            Aim::Rate(..)
            | Aim::Currency
            | Aim::Dates(_)
            | Aim::Repo(_)
            | Aim::Expense(_)
            | Aim::Fee(_)
            | Aim::RepeatDays(_) => {}
        }
        self.close_picker(window, cx);
    }

    /// Mark done or Reopen (`domain::done_toggle`); a toast says so when there is nowhere to go.
    pub(super) fn toggle_done(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.target() else {
            return;
        };
        let state = {
            let model = self.engine.model();
            let Some(issue) = model.issue(id) else {
                return;
            };
            let mut states: Vec<_> = model
                .states()
                .filter(|s| s.project == issue.project)
                .collect();
            states.sort_by(|a, b| a.sort_key.cmp(&b.sort_key));
            let states: Vec<_> = states.iter().map(|s| (s.id, s.category)).collect();
            domain::done_toggle(&states, issue.state)
        };
        match state {
            Some(state) => self.pick_all(&[id], Value::State(state), cx),
            None => self.show_toast("This project has no status to move it to.", cx),
        }
    }

    /// Gives every issue in `ids` `value`, as one undo step.
    fn pick_all(&mut self, ids: &[IssueId], value: Value, cx: &mut Context<Self>) {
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
        let (property, ids) = match self.picker.as_ref().map(|open| &open.aim) {
            Some(Aim::Field(property, ids)) => (*property, ids.clone()),
            Some(Aim::Log(issue, day)) => {
                let issue = *issue;
                let day = *day;
                self.typed_worklog(issue, day, text, cx);
                self.close_picker(window, cx);
                return;
            }
            Some(Aim::Entry(id)) => {
                let id = *id;
                self.typed_entry(id, text, cx);
                self.close_picker(window, cx);
                return;
            }
            Some(Aim::Budget(project, kind)) => {
                let (project, kind) = (*project, *kind);
                self.typed_budget(project, kind, text, cx);
                self.close_picker(window, cx);
                return;
            }
            Some(Aim::Rate(project, user)) => {
                let (project, user) = (*project, *user);
                self.typed_rate(project, user, text, cx);
                self.close_picker(window, cx);
                return;
            }
            Some(Aim::Currency) => {
                self.typed_currency(text, cx);
                self.close_picker(window, cx);
                return;
            }
            Some(Aim::MilestoneTarget(id)) => {
                let id = *id;
                if let Ok(day) = text.parse() {
                    self.set_milestone_target(id, Some(day), cx);
                }
                self.close_picker(window, cx);
                return;
            }
            Some(Aim::Dates(project)) => {
                let project = *project;
                self.typed_dates(project, text, cx);
                self.close_picker(window, cx);
                return;
            }
            Some(Aim::Repo(project)) => {
                let project = *project;
                self.typed_repo(project, text, cx);
                self.close_picker(window, cx);
                return;
            }
            Some(Aim::Expense(project)) => {
                let project = *project;
                self.typed_expense(project, text, cx);
                self.close_picker(window, cx);
                return;
            }
            Some(Aim::Fee(project)) => {
                let project = *project;
                self.typed_fee(project, text, cx);
                self.close_picker(window, cx);
                return;
            }
            Some(Aim::RepeatDays(template)) => {
                let template = *template;
                self.typed_repeat_days(template, text, cx);
                self.close_picker(window, cx);
                return;
            }
            Some(Aim::NewIssue(_)) => {
                self.close_picker(window, cx);
                self.open_new_issue(text, None, window, cx);
                return;
            }
            _ => return,
        };
        match property {
            Property::Labels => self.create_label(&ids, text, cx),
            Property::Milestone => self.create_milestone(&ids, text, cx),
            Property::Cycle => self.create_cycle(&ids, text, cx),
            Property::Due => {
                if let Ok(day) = text.parse() {
                    self.pick_all(&ids, Value::Due(Some(day)), cx);
                }
            }
            Property::Estimate => {
                if let Ok(points) = text.parse() {
                    self.pick_all(&ids, Value::Estimate(Some(points)), cx);
                }
            }
            Property::Status
            | Property::Priority
            | Property::Assignee
            | Property::Type
            | Property::Parent => {}
        }
        self.close_picker(window, cx);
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
                let mut members: Vec<_> = model
                    .members()
                    .filter(|m| m.status == domain::MembershipStatus::Active)
                    .collect();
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
            | Property::Cycle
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
            Value::Cycle(cycle) if cycle != issue.cycle => patch(IssuePatch {
                cycle: Some(Set::from_option(cycle)),
                ..IssuePatch::default()
            }),
            Value::Due(due) if due != issue.due => patch(IssuePatch {
                due: Some(Set::from_option(due)),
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
            | Value::Role(_)
            | Value::ProjectRole(_)
            | Value::Reaction(_)
            | Value::Label(_)
            | Value::Parent(_)
            | Value::Milestone(_)
            | Value::Cycle(_)
            | Value::Due(_)
            | Value::Estimate(_)
            | Value::Minutes(_)
            | Value::RemoveEntry
            | Value::ClearBudget
            | Value::Zone(_)
            | Value::Billing(_)
            | Value::Template(_)
            | Value::NewIssue => return None,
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
                InputEvent::Blur if ours => this.save_description(false, window, cx),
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

    /// True if the description was being edited: Esc throws the edit away.
    pub(super) fn cancel_description(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(editing) = self
            .panel
            .as_mut()
            .and_then(|panel| panel.description.take())
        else {
            return false;
        };
        self.refocus(editing.back, window, cx);
        cx.notify();
        true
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
    let (properties, category) = properties(&model, issue);
    let leads = Leads {
        category,
        priority: issue.priority,
        assignee: issue
            .assignee
            .and_then(|user| model.members().find(|m| m.user == user))
            .map(|member| member.name.clone()),
    };
    let mut chips = (!issue.labels.is_empty()).then(|| label_chips(&model, issue, &p));
    let sections = planning::sections(&model, issue);
    let git = github::section(&model, issue);
    let time = time::section(&model, issue);
    let description = issue.description_md.clone();
    let thread_view = thread::view(&model, issue, &panel.thread);
    let region = format!("{number} {} details", issue.title);
    let project = model.project(issue.project).map_or_else(
        || (String::new(), p.accent),
        |project| (project.name.clone(), theme::hex(&project.color, p.accent)),
    );
    let meta = created(&model, issue);
    let done = category.is_some_and(|look| look.category == StatusCategory::Done);
    let viewers = viewer_names(&model, issue.id);
    let unset = unset_extras(&model, issue);
    drop(model);
    let add = add_property(&unset, &panel.properties[0]);
    let rows: Vec<_> = properties
        .into_iter()
        .zip(&panel.properties)
        .filter(|((property, ..), _)| !unset.contains(property))
        .map(|((property, name, value), focus)| {
            let lead = leads.of(property, &p, cx);
            let shown = match property {
                Property::Labels => chips.take(),
                _ => None,
            };
            property_row(property, name, value, lead, shown, focus, &p, cx)
        })
        .collect();
    let body = description_view(
        panel.description.as_ref(),
        &panel.description_focus,
        description,
        &p,
        cx,
    );
    let sections = planning::render_sections(sections, &mut panel.sections, &p, cx);
    let time = time::render_section(time, &mut panel.sections, &p, cx);
    let git = git.map(|lines| github::render_section(lines, &mut panel.sections, &p, cx));
    let thread = thread::render(&mut panel.thread, thread_view, &p, cx);
    Some(
        sheet(region, &page)
            .child(header(&number, project, steps, &viewers, &p, cx))
            .child(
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
                    .child(
                        div()
                            .debug_selector(|| "sheet-title".to_owned())
                            .text_size(px(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(Input::new(&panel.title).aria_label("Title")),
                    )
                    .child(details(rows, add, &p))
                    .child(divided(titled("Description", body, &p), &p))
                    .children([sections, time].map(|section| divided(section, &p)))
                    .children(git.map(|section| divided(section, &p)))
                    .child(divided(thread, &p)),
            )
            .child(footer(meta, done, &p))
            .into_any_element(),
    )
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
        .border_l_1()
        .border_color(page.b1)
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

/// The rarely set properties this issue has no value for: their rows stay hidden until set.
fn unset_extras(model: &client::Model, issue: &protocol::IssueRow) -> Vec<Property> {
    let cycle_unset = issue
        .cycle
        .and_then(|id| model.cycle(id))
        .is_none_or(|cycle| cycle.archived);
    [
        (Property::Parent, issue.parent.is_none()),
        (Property::Milestone, issue.milestone.is_none()),
        (Property::Cycle, cycle_unset),
        (Property::Estimate, issue.estimate.is_none()),
    ]
    .into_iter()
    .filter_map(|(property, unset)| unset.then_some(property))
    .collect()
}

/// "Add property": a menu of the hidden rows; each opens its picker, as its key does.
fn add_property(unset: &[Property], focus: &FocusHandle) -> Option<AnyElement> {
    if unset.is_empty() {
        return None;
    }
    let unset = unset.to_vec();
    let focus = focus.clone();
    Some(
        div()
            .pt_1()
            .flex()
            .child(
                ui::Button::new("add-property")
                    .debug_selector(|| "add-property".to_owned())
                    .label("Add property")
                    .ghost()
                    .small()
                    .dropdown_menu(move |menu, _, _| {
                        unset
                            .iter()
                            .fold(menu.action_context(focus.clone()), |menu, property| {
                                let (label, action): (&str, Box<dyn gpui_kit::Action>) =
                                    match property {
                                        Property::Parent => ("Parent…", Box::new(PickParent)),
                                        Property::Milestone => {
                                            ("Milestone…", Box::new(PickMilestone))
                                        }
                                        Property::Cycle => ("Sprint…", Box::new(PickCycle)),
                                        _ => ("Estimate…", Box::new(PickEstimate)),
                                    };
                                menu.menu(label, action)
                            })
                    }),
            )
            .into_any_element(),
    )
}

/// A section heading over its content.
fn titled(name: &'static str, body: impl IntoElement, p: &theme::Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.text_muted)
                .child(name),
        )
        .child(body)
}

/// Who else has the issue open, by name.
fn viewer_names(model: &client::Model, issue: IssueId) -> Vec<String> {
    model
        .viewers(issue)
        .into_iter()
        .map(|user| {
            model
                .member(user)
                .map_or_else(|| "Someone".to_owned(), |m| m.name.clone())
        })
        .collect()
}

/// The sheet's header: where the issue lives and its key, who else has it open, then Previous,
/// Next, Copy and Close (`Main.dc.html:204-213`).
fn header(
    number: &str,
    project: (String, Rgba),
    steps: bool,
    viewers: &[String],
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
                .accessibility_label("Delete, Ctrl+Delete")
                .text_color(page.bad_fg)
                .child("Delete")
                .on_click(|_, window, cx| window.dispatch_action(Box::new(ArchiveIssue), cx)),
        )
        .child(
            ui::sheet_button("panel-done", label, true, p)
                .accessibility_label(format!("{label}, Shift+D"))
                .px(px(14.))
                .gap(px(6.))
                .child(ui::icon(Icon::MarkDone, 13., page.onpri))
                .child(label)
                .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleDone), cx)),
        )
}

/// Who else has this issue open: up to three initials, the rest as "+N".
fn viewing(names: &[String], p: &theme::Palette) -> Option<impl IntoElement> {
    let label = match names {
        [] => return None,
        [one] => format!("{one} is viewing"),
        [first, rest @ ..] => format!("{first} and {} more are viewing", rest.len()),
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
                    .map(|name| ui::avatar(name, 22., true, p)),
            )
            .when(more > 0, |row| {
                row.child(div().text_size(px(11.)).child(format!("+{more}")))
            }),
    )
}

/// "Status   ◌ Todo": the name on the left, a button that opens the picker on the right.
/// `shown` replaces the value's text on screen; the accessible name keeps it.
#[expect(
    clippy::too_many_arguments,
    reason = "one row's parts; a struct would only rename them"
)]
fn property_row(
    property: Property,
    name: &'static str,
    value: String,
    lead: Option<AnyElement>,
    shown: Option<Div>,
    focus: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    div()
        .h(px(34.))
        .flex()
        .items_center()
        .child(
            div()
                .w(px(104.))
                .flex_none()
                .text_size(px(13.))
                .text_color(p.text_muted)
                .child(name),
        )
        .child(
            control(
                SharedString::from(format!("property-{name}")),
                Role::Button,
                format!("{name}: {value}"),
                focus,
                p,
            )
            .flex_1()
            .h_full()
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_picker(property, window, cx);
            }))
            .children(lead)
            .map(|button| match shown {
                Some(shown) => button.child(shown),
                None => button.child(value),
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
            .child(Textarea::new(&editing.editor).aria_label("Description"))
            .child(
                ui::form_actions("Ctrl+Enter saves · Esc cancels", p)
                    .child(
                        ui::form_button("description-cancel", "Cancel", false).on_click(
                            cx.listener(|this, _, window, cx| {
                                this.cancel_description(window, cx);
                            }),
                        ),
                    )
                    .child(ui::form_button("description-save", "Save", true).on_click(
                        cx.listener(|this, _, window, cx| {
                            this.save_description(true, window, cx);
                        }),
                    )),
            )
            .into_any_element();
    }
    let shown = if text.trim().is_empty() {
        div()
            .text_color(p.text_faint)
            .child("Add a description… (E)")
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
    control("description", Role::Button, "Description", focus, p)
        .aria_keyshortcuts("E")
        .min_h(px(64.))
        .p_2()
        .on_click(cx.listener(|this, _, window, cx| this.edit_description(window, cx)))
        .child(shown)
        .into_any_element()
}

/// Each property's name and shown value, plus how its status icon draws.
fn properties(
    model: &client::Model,
    issue: &protocol::IssueRow,
) -> (
    [(Property, &'static str, String); 10],
    Option<theme::StatusLook>,
) {
    let state = model.states().find(|s| s.id == issue.state);
    let assignee = issue.assignee.map_or_else(
        || "Nobody".to_owned(),
        |user| {
            model
                .members()
                .find(|m| m.user == user)
                .map_or_else(|| "Former member".to_owned(), |m| m.name.clone())
        },
    );
    let labels: Vec<_> = issue
        .labels
        .iter()
        .filter_map(|id| model.label(*id))
        .map(|label| label.name.as_str())
        .collect();
    let labels = if labels.is_empty() {
        "No labels".to_owned()
    } else {
        labels.join(", ")
    };
    let parent = issue.parent.and_then(|id| model.issue(id)).map_or_else(
        || "No parent".to_owned(),
        |parent| format!("{} {}", planning::issue_key(model, parent), parent.title),
    );
    let milestone = issue
        .milestone
        .and_then(|id| model.milestone(id))
        .map_or_else(|| "No milestone".to_owned(), |m| m.name.clone());
    let today = planning::today();
    let cycle = issue
        .cycle
        .and_then(|id| model.cycle(id))
        .filter(|c| !c.archived)
        .map_or_else(|| "No cycle".to_owned(), |c| planning::cycle_text(c, today));
    let done = state
        .is_some_and(|s| matches!(s.category, StatusCategory::Done | StatusCategory::Canceled));
    let due = issue.due.map_or_else(
        || "No due date".to_owned(),
        |day| {
            let text = planning::date_text(day, today);
            if day < today && !done {
                format!("{text}, overdue")
            } else {
                text
            }
        },
    );
    let points = issue
        .estimate
        .map_or_else(|| "No estimate".to_owned(), planning::points_text);
    let rows = [
        (
            Property::Status,
            "Status",
            state.map_or_else(String::new, |s| s.name.clone()),
        ),
        (
            Property::Priority,
            "Priority",
            priority_label(issue.priority).to_owned(),
        ),
        (Property::Assignee, "Assignee", assignee),
        (
            Property::Type,
            "Type",
            type_label(issue.issue_type).to_owned(),
        ),
        (Property::Labels, "Labels", labels),
        (Property::Parent, "Parent", parent),
        (Property::Milestone, "Milestone", milestone),
        (Property::Cycle, "Cycle", cycle),
        (Property::Due, "Due date", due),
        (Property::Estimate, "Estimate", points),
    ];
    (rows, state.map(theme::StatusLook::of))
}

/// The issue's labels as coloured chips; colour is never the only cue, the name is there too.
fn label_chips(model: &client::Model, issue: &protocol::IssueRow, p: &theme::Palette) -> Div {
    div().flex().flex_wrap().gap_1().children(
        issue
            .labels
            .iter()
            .filter_map(|id| model.label(*id))
            .map(|label| {
                div()
                    .px_1p5()
                    .flex()
                    .items_center()
                    .gap_1()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(p.border)
                    .text_size(px(12.))
                    .child(
                        div()
                            .size(px(8.))
                            .rounded_full()
                            .bg(theme::hex(&label.color, p.text_muted)),
                    )
                    .child(label.name.clone())
            }),
    )
}

/// What the reference shows before a property's value: the status icon, the priority icon, the
/// assignee's avatar.
struct Leads {
    category: Option<theme::StatusLook>,
    priority: domain::Priority,
    assignee: Option<String>,
}

impl Leads {
    fn of(&self, property: Property, p: &theme::Palette, cx: &gpui_kit::App) -> Option<AnyElement> {
        match property {
            Property::Status => self.category.map(|category| {
                theme::status_icon("panel-status", category, cx).into_any_element()
            }),
            Property::Priority => {
                crate::components::priority::flag("panel-priority", self.priority, 14., p.mode)
                    .map(IntoElement::into_any_element)
            }
            Property::Assignee => self
                .assignee
                .as_deref()
                .map(|name| ui::avatar(name, 20., false, p).into_any_element()),
            _ => None,
        }
    }
}

/// The issue's properties in one card, with Add property under them.
fn details(rows: Vec<impl IntoElement>, add: Option<AnyElement>, p: &theme::Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .p(px(6.))
        .rounded(px(10.))
        .border_1()
        .border_color(p.card_border)
        .bg(p.raised.opacity(0.35))
        .children(rows)
        .children(add.map(|add| div().px(px(4.)).pb(px(2.)).child(add)))
}

/// A section under the details, set apart by a hairline above it.
fn divided(section: impl IntoElement, p: &theme::Palette) -> Div {
    div()
        .pt(px(16.))
        .border_t_1()
        .border_color(p.border)
        .child(section)
}
