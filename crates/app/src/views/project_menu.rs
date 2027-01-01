//! What a project's managers do to the project itself: rename it, change its colour, lead or
//! health, archive it, and bring an archived one back. From Ctrl+K, the button beside the
//! project's name, or a right-click on its row in the sidebar.
use domain::{Health, ProjectId, ProjectRole, UserId, can_lead, project_name};
use gpui_kit::{
    Div, FocusHandle, MouseButton, Stateful, Window,
    component::menu::{ContextMenu, ContextMenuExt, PopupMenu},
    prelude::*,
};
use protocol::{Assignee, Op, ProjectPatch, Set};

use super::{
    ArchiveProject, ChangeProjectColor, ImportTasks, RenameProject, RestoreProject,
    SetProjectHealth, SetProjectLead, Workspace,
    confirm::{self, Question},
    history::Place,
    mine::Kind,
    panel::Aim,
    picker::{Choice, Picker, Typed, Value},
    project_header::health_text,
};
use crate::{components::menu::row, icons::Icon, theme::PROJECT_COLORS};

/// The names of `PROJECT_COLORS`, in its order.
const COLOR_NAMES: [&str; PROJECT_COLORS.len()] =
    ["Indigo", "Teal", "Orange", "Pink", "Grey", "Green"];

/// The commands from anywhere, for the selected project.
pub(super) fn actions(root: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    on_project(root, None, cx).on_action(cx.listener(|this, _: &RestoreProject, window, cx| {
        this.pick_restored(window, cx);
    }))
}

/// Runs the project commands that reach `element` on `project`, or on the selected one.
fn on_project(
    element: Stateful<Div>,
    project: Option<ProjectId>,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    element
        .on_action(cx.listener(move |this, _: &RenameProject, window, cx| {
            this.pick_project_name(project, window, cx);
        }))
        .on_action(
            cx.listener(move |this, _: &ChangeProjectColor, window, cx| {
                this.pick_project_color(project, window, cx);
            }),
        )
        .on_action(cx.listener(move |this, _: &SetProjectLead, window, cx| {
            this.pick_project_lead(project, window, cx);
        }))
        .on_action(cx.listener(move |this, _: &SetProjectHealth, window, cx| {
            this.pick_project_health(project, window, cx);
        }))
        .on_action(cx.listener(move |this, _: &ImportTasks, window, cx| {
            this.start_import(project, window, cx);
        }))
        .on_action(cx.listener(move |this, _: &ArchiveProject, window, cx| {
            this.archive_project(project, window, cx);
        }))
}

/// The project menu. Each item is the action its key runs, sent to what holds `focus`.
pub(super) fn project_menu(menu: PopupMenu, focus: FocusHandle) -> PopupMenu {
    menu.action_context(focus)
        .item(row(Icon::Edit, "Rename…", RenameProject))
        .item(row(Icon::NavPreferences, "Colour…", ChangeProjectColor))
        .item(row(Icon::User, "Lead…", SetProjectLead))
        .item(row(Icon::Trend, "Health…", SetProjectHealth))
        .separator()
        .item(row(Icon::Csv, "Import tasks…", ImportTasks))
        .separator()
        .item(row(Icon::Bin, "Archive project", ArchiveProject).danger())
}

/// `row`, which stands for `project`: the commands act on that project while `focus` is on the
/// row, and a right-click opens the menu for people who may change it.
pub(super) fn with_project_menu(
    this: &Workspace,
    row: Stateful<Div>,
    project: ProjectId,
    focus: &FocusHandle,
    cx: &mut Context<Workspace>,
) -> ContextMenu<Stateful<Div>> {
    let may_manage = this.may_manage(project);
    let (pressed, focus) = (focus.clone(), focus.clone());
    on_project(row, Some(project), cx)
        .on_mouse_down(MouseButton::Right, move |_, window, cx| {
            pressed.focus(window, cx);
        })
        .context_menu(move |menu, _, _| {
            if may_manage {
                project_menu(menu, focus.clone())
            } else {
                menu
            }
        })
}

fn plain(label: impl Into<gpui_kit::SharedString>, value: Value) -> Choice {
    Choice {
        label: label.into(),
        value,
        icon: None,
        detail: None,
    }
}

impl Workspace {
    /// Whether the user may change `project` itself.
    pub(super) fn may_manage(&self, project: ProjectId) -> bool {
        self.may_plan(project).1
    }

    /// `project`, or the selected one, with its name when the user may change it; else says why
    /// not.
    fn managed(
        &mut self,
        project: Option<ProjectId>,
        cx: &mut Context<Self>,
    ) -> Option<(ProjectId, String)> {
        let found = project.or(self.selected).and_then(|id| {
            let model = self.engine.model();
            let row = model.project(id).filter(|row| !row.archived)?;
            Some((id, row.name.clone()))
        });
        let Some((id, name)) = found else {
            self.show_toast("Open a project first.", cx);
            return None;
        };
        if !self.may_manage(id) {
            self.show_toast(format!("Only admins and the lead can change {name}."), cx);
            return None;
        }
        Some((id, name))
    }

    fn pick_project_name(
        &mut self,
        project: Option<ProjectId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((id, name)) = self.managed(project, cx) else {
            return;
        };
        self.show_picker(Aim::Project(id), window, cx, |window, cx| {
            Picker::new(format!("Rename {name}"), Vec::new(), None, window, cx).typed(Typed {
                offer: std::rc::Rc::new(|typed| {
                    let name = project_name(typed).ok()?;
                    Some(format!("Rename to “{name}”"))
                }),
                hint: "Type the new name, up to 100 characters. The key stays the same.",
            })
        });
    }

    fn pick_project_color(
        &mut self,
        project: Option<ProjectId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((id, name)) = self.managed(project, cx) else {
            return;
        };
        let now = self.engine.model().project(id).map(|p| p.color.clone());
        let current = PROJECT_COLORS.into_iter().find(|color| {
            now.as_ref()
                .is_some_and(|now| now.eq_ignore_ascii_case(color))
        });
        let choices = COLOR_NAMES
            .into_iter()
            .zip(PROJECT_COLORS)
            .map(|(label, color)| plain(label, Value::Color(color)))
            .collect();
        self.show_picker(Aim::Project(id), window, cx, |window, cx| {
            let title = format!("Colour of {name}");
            Picker::new(title, choices, current.map(Value::Color), window, cx)
        });
    }

    fn pick_project_lead(
        &mut self,
        project: Option<ProjectId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((id, name)) = self.managed(project, cx) else {
            return;
        };
        let (lead, mut people) = {
            let model = self.engine.model();
            let people: Vec<_> = model
                .members()
                .filter(|m| can_lead(model.held(m).kind, m.status))
                .map(|m| (m.name.clone(), m.user))
                .collect();
            (model.project(id).and_then(|p| p.lead), people)
        };
        people.sort_by_cached_key(|(name, user)| (name.to_lowercase(), *user));
        let mut choices = vec![plain("No lead", Value::Assignee(None))];
        choices.extend(
            people
                .into_iter()
                .map(|(name, user)| plain(name, Value::Assignee(Some(user)))),
        );
        self.show_picker(Aim::Project(id), window, cx, |window, cx| {
            let title = format!("Lead of {name}");
            Picker::new(title, choices, Value::Assignee(lead), window, cx)
        });
    }

    fn pick_project_health(
        &mut self,
        project: Option<ProjectId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((id, name)) = self.managed(project, cx) else {
            return;
        };
        let now = self.engine.model().project(id).and_then(|p| p.health);
        let mut choices = vec![plain("Work it out from the dates", Value::Health(None))];
        choices.extend(
            [Health::OnTrack, Health::AtRisk, Health::OffTrack]
                .map(|health| plain(health_text(health), Value::Health(Some(health)))),
        );
        self.show_picker(Aim::Project(id), window, cx, |window, cx| {
            let title = format!("Health of {name}");
            Picker::new(title, choices, Value::Health(now), window, cx)
        });
    }

    /// The archived projects this person may bring back.
    fn pick_restored(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut archived: Vec<_> = self
            .engine
            .model()
            .projects()
            .filter(|p| p.archived)
            .map(|p| (format!("{} ({})", p.name, p.key), p.id))
            .collect();
        archived.retain(|(_, id)| self.may_manage(*id));
        if archived.is_empty() {
            return self.show_toast("There is no archived project you can restore.", cx);
        }
        archived.sort_unstable();
        let choices = archived
            .into_iter()
            .map(|(label, id)| plain(label, Value::Project(id)))
            .collect();
        self.show_picker(Aim::Restore, window, cx, |window, cx| {
            Picker::new("Restore a project", choices, None, window, cx)
        });
    }

    /// A pick in one of these pickers, which closes it.
    pub(super) fn project_picked(
        &mut self,
        project: Option<ProjectId>,
        value: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_picker(window, cx);
        match (project, value) {
            (None, Value::Project(id)) => self.restore_project(id, window, cx),
            (Some(id), Value::Assignee(lead)) => self.set_lead(id, lead, cx),
            (Some(id), Value::Color(color)) => {
                let patch = ProjectPatch {
                    color: Some(color.to_owned()),
                    ..ProjectPatch::default()
                };
                self.change_project(id, patch, |name| format!("{name} has a new colour."), cx);
            }
            (Some(id), Value::Health(health)) => {
                let patch = ProjectPatch {
                    health: Some(Set::from_option(health)),
                    ..ProjectPatch::default()
                };
                let said = |name: &str| match health {
                    Some(health) => format!("{name} is set to {}.", health_text(health)),
                    None => format!("{name} takes its health from its dates."),
                };
                self.change_project(id, patch, said, cx);
            }
            _ => {}
        }
    }

    pub(super) fn typed_project_name(
        &mut self,
        project: ProjectId,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        let Ok(name) = project_name(text) else {
            return;
        };
        let patch = ProjectPatch {
            name: Some(name.to_owned()),
            ..ProjectPatch::default()
        };
        self.change_project(project, patch, |old| format!("{old} is now {name}."), cx);
    }

    /// Sends `patch` with one Undo; `said` tells what happened from the name before it.
    fn change_project(
        &mut self,
        id: ProjectId,
        patch: ProjectPatch,
        said: impl FnOnce(&str) -> String,
        cx: &mut Context<Self>,
    ) {
        let Some(text) = self.engine.model().project(id).map(|p| said(&p.name)) else {
            return;
        };
        if let Some(step) = self.edit(vec![Op::UpdateProject { id, patch }], cx) {
            self.show_undo(text, step, cx);
        }
    }

    /// Makes `lead` the lead. The Lead role in the project is part of the same step, so one Undo
    /// takes both back.
    fn set_lead(&mut self, project: ProjectId, lead: Option<UserId>, cx: &mut Context<Self>) {
        let (text, role) = {
            let model = self.engine.model();
            let Some(row) = model.project(project) else {
                return;
            };
            let name = &row.name;
            let person = lead.and_then(|user| model.member(user));
            let text = person.map_or_else(
                || format!("{name} has no lead."),
                |person| format!("{} leads {name}.", person.name),
            );
            let lacks =
                |user: &UserId| model.project_role(project, *user) != Some(ProjectRole::Lead);
            (text, lead.filter(lacks))
        };
        let mut ops: Vec<Op> = role
            .map(|user| Op::SetProjectRole {
                project,
                user,
                role: Some(ProjectRole::Lead),
            })
            .into_iter()
            .collect();
        ops.push(Op::UpdateProject {
            id: project,
            patch: ProjectPatch {
                lead: Some(lead.map_or(Assignee::Nobody, Assignee::User)),
                ..ProjectPatch::default()
            },
        });
        if let Some(step) = self.edit(ops, cx) {
            self.show_undo(text, step, cx);
        }
    }

    fn archive_project(
        &mut self,
        project: Option<ProjectId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((id, name)) = self.managed(project, cx) else {
            return;
        };
        let question = Question {
            title: format!("Archive {name}?"),
            text: "It leaves the sidebar for everyone. Its tasks and time are kept, and you can \
                   restore it later."
                .to_owned(),
            verb: "Archive project",
            icon: Icon::Vault,
        };
        let op = Op::ArchiveProject { id, archived: true };
        let yes = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            if let Some(step) = this.edit(vec![op], cx) {
                this.leave_archived(window, cx);
                let done = format!("Archived {name}. Its tasks and time are kept.");
                this.show_undo(done, step, cx);
            }
        };
        confirm::ask(question, yes, window, cx);
    }

    fn restore_project(&mut self, id: ProjectId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.engine.model().project(id).map(|p| p.name.clone()) else {
            return;
        };
        let op = Op::ArchiveProject {
            id,
            archived: false,
        };
        if let Some(step) = self.edit(vec![op], cx) {
            self.select_project(id, window, cx);
            self.focus.focus(window, cx);
            self.show_undo(format!("Restored {name}."), step, cx);
        }
    }

    /// The project whose page shows; `None` on the pages of the whole workspace.
    fn shown_project(&self) -> Option<ProjectId> {
        match self.place() {
            Place::Issues(_) if self.timesheet.is_some() || self.reports.is_some() => None,
            Place::Issues(project) | Place::Insights(project) => project,
            Place::Budget(project) | Place::Subscriptions(project) | Place::Github(project) => {
                Some(project)
            }
            Place::Home
            | Place::MyIssues
            | Place::Inbox
            | Place::Chat
            | Place::People
            | Place::Work(_) => None,
        }
    }

    /// Leaves an archived project: its page gives way to Home, its open task closes, and an open
    /// project is the selected one. Says so when something on screen went away.
    pub(super) fn leave_archived(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let page = self.shown_project();
        let sheet = self.panel.as_ref().map(|panel| panel.issue);
        let (page, sheet, selected) = {
            let model = self.engine.model();
            let archived = |id: ProjectId| model.project(id).filter(|p| p.archived);
            let selected = self
                .selected
                .filter(|id| model.is_open(*id))
                .or_else(|| model.projects().filter(|p| !p.archived).map(|p| p.id).min());
            let sheet = sheet.and_then(|id| archived(model.issue(id)?.project));
            (
                page.and_then(archived).map(|p| p.name.clone()),
                sheet.map(|p| p.name.clone()),
                selected,
            )
        };
        if sheet.is_some() {
            self.picker = None;
            self.panel = None;
            self.release_thread();
        }
        if self.selected != selected {
            if self.selected.is_some() {
                self.issue_dialog = None;
                self.reset_view();
            }
            self.selected = selected;
            cx.notify();
        }
        if page.is_some() {
            self.picker = None;
            self.open_mine(Kind::Home, window, cx);
        }
        if let Some(name) = page.or(sheet) {
            self.show_toast(format!("{name} was archived, so it was closed."), cx);
        }
    }
}
