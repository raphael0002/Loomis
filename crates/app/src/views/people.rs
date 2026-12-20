//! People (Ctrl+Shift+M): everyone in the workspace with their role, invite state and role in
//! the open project. Admins invite by email (I), change roles (R, Shift+R) and archive
//! (Shift+Delete); anyone copies an invite (Shift+C). Who may do what comes from `domain`.
use std::collections::HashMap;

use crate::scale::px;
use domain::{
    FinanceDenied, MembershipStatus, ProjectId, ProjectRole, UserId, WorkspaceRole, can_invite,
    can_manage_member, can_set_project_role, finance_denied, invite_email, invitee_name,
};
use gpui_kit::{
    AnyElement, ClipboardItem, Div, ElementId, Entity, FocusHandle, FontWeight, Role, SharedString,
    Stateful, Subscription, Window,
    component::{
        Sizable,
        button::{Button, ButtonVariants},
        input::{Input, InputEvent, InputState},
        switch::Switch,
    },
    div,
    prelude::*,
};
use protocol::Op;
use uuid::Uuid;

use super::{
    ArchivePerson, ChangeCurrency, ChangeProjectRole, ChangeRole, ChangeTimeZone, CopyInvite,
    InvitePeople, OpenPeople, ToggleFinance, ToggleTheme, Workspace, commands,
    panel::Aim,
    picker::{Choice, Picker, Value},
    sidebar::control,
};
use crate::{icons::Icon, theme, ui};

pub(super) struct People {
    /// The screen itself, focused while no row can be, so its keys still work.
    focus: FocusHandle,
    rows: HashMap<UserId, FocusHandle>,
    invite: Option<Invite>,
    /// The settings section shown.
    section: Section,
    /// General, Members, Shortcuts.
    tabs: [FocusHandle; 3],
    /// Invite people, then General's time zone, currency and theme buttons.
    buttons: [FocusHandle; 4],
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    General,
    Members,
    Shortcuts,
}

/// Enter in either invite field sends it.
fn enter_invite(
    this: &mut Workspace,
    _: &Entity<InputState>,
    event: &InputEvent,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    if let InputEvent::PressEnter { .. } = event {
        this.send_invite(window, cx);
    }
}

/// The fields while an invite is typed: a name (optional), the email and the starting role.
type InviteRow = (
    Entity<InputState>,
    Entity<InputState>,
    WorkspaceRole,
    FocusHandle,
);

struct Invite {
    name: Entity<InputState>,
    email: Entity<InputState>,
    role: WorkspaceRole,
    role_focus: FocusHandle,
    _events: [Subscription; 2],
}

/// One member as the screen shows them.
struct Person {
    user: UserId,
    name: String,
    email: String,
    role: WorkspaceRole,
    invited: bool,
    archived: bool,
    /// May see rates, costs and money budgets.
    finance: bool,
    project_role: Option<ProjectRole>,
}

/// Picker order, most rights first.
const ROLES: [(WorkspaceRole, &str, &str); 4] = [
    (
        WorkspaceRole::Owner,
        "Owner",
        "Everything, including owners",
    ),
    (WorkspaceRole::Admin, "Admin", "Manages people and projects"),
    (WorkspaceRole::Member, "Member", "Works in their projects"),
    (
        WorkspaceRole::Guest,
        "Guest",
        "Only issues assigned to them",
    ),
];

const PROJECT_ROLES: [(Option<ProjectRole>, &str, &str); 4] = [
    (Some(ProjectRole::Lead), "Lead", "Manages the project"),
    (
        Some(ProjectRole::Member),
        "Member",
        "Creates and edits issues",
    ),
    (Some(ProjectRole::Viewer), "Viewer", "Reads and comments"),
    (None, "Not in project", "No access to a private project"),
];

const fn role_label(role: WorkspaceRole) -> &'static str {
    match role {
        WorkspaceRole::Owner => "Owner",
        WorkspaceRole::Admin => "Admin",
        WorkspaceRole::Member => "Member",
        WorkspaceRole::Guest => "Guest",
    }
}

const fn project_role_label(role: ProjectRole) -> &'static str {
    match role {
        ProjectRole::Lead => "Lead",
        ProjectRole::Member => "Member",
        ProjectRole::Viewer => "Viewer",
    }
}

impl Person {
    /// What a screen reader says for the row, and what tests look for.
    fn label(&self, project: Option<&str>) -> String {
        let mut label = format!("{}, {}, {}", self.name, self.email, role_label(self.role));
        if self.invited {
            label.push_str(", invited");
        }
        if self.archived {
            label.push_str(", archived");
        }
        if let (Some(role), Some(project)) = (self.project_role, project) {
            label = format!("{label}, {} in {project}", project_role_label(role));
        }
        if self.finance {
            label.push_str(", finance");
        }
        label
    }
}

/// Opening People, inviting and changing people, wherever focus is in the workspace.
pub(super) fn actions(
    root: gpui_kit::Stateful<gpui_kit::Div>,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    root.on_action(cx.listener(|this, _: &OpenPeople, window, cx| this.open_people(window, cx)))
        .on_action(cx.listener(|this, _: &InvitePeople, window, cx| {
            this.start_invite(window, cx);
        }))
        .on_action(cx.listener(|this, _: &ChangeRole, window, cx| this.pick_role(window, cx)))
        .on_action(cx.listener(|this, _: &ChangeProjectRole, window, cx| {
            this.pick_project_role(window, cx);
        }))
        .on_action(cx.listener(|this, _: &ArchivePerson, window, cx| {
            this.toggle_archived(window, cx);
        }))
        .on_action(cx.listener(|this, _: &CopyInvite, window, cx| this.copy_invite(window, cx)))
        .on_action(cx.listener(|this, _: &ToggleFinance, window, cx| {
            this.toggle_finance(window, cx);
        }))
}

impl Workspace {
    pub(super) fn open_people(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_inbox(window, cx);
        self.close_budget(window, cx);
        self.close_insights(window, cx);
        self.close_github(window, cx);
        self.close_docs(window, cx);
        self.close_sprints(window, cx);
        self.close_mine(window, cx);
        self.close_timesheet(window, cx);
        self.close_reports(window, cx);
        self.close_triage(window, cx);
        self.close_timeline(window, cx);
        if self.people.is_none() {
            self.close_picker(window, cx);
            self.people = Some(People {
                focus: cx.focus_handle(),
                rows: HashMap::new(),
                invite: None,
                section: Section::Members,
                tabs: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
                buttons: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            });
        }
        if let Some(people) = &mut self.people {
            people.section = Section::Members;
        }
        self.focus_first_person(window, cx);
        cx.notify();
    }

    pub(super) fn focus_first_person(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.people_shown().first() {
            Some(first) => self.focus_person(first.user, window, cx),
            None => {
                if let Some(people) = &self.people {
                    people.focus.focus(window, cx);
                }
            }
        }
    }

    /// True if People was open; the issues come back.
    pub(super) fn close_people(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.people.take().is_none() {
            return false;
        }
        self.focus.focus(window, cx);
        true
    }

    /// True if the invite field was open.
    pub(super) fn close_invite(&mut self) -> bool {
        self.people
            .as_mut()
            .and_then(|people| people.invite.take())
            .is_some()
    }

    /// Members in screen order: active first, then by role and name.
    fn people_shown(&self) -> Vec<Person> {
        let model = self.engine.model();
        let mut people: Vec<Person> = model
            .members()
            .map(|member| Person {
                user: member.user,
                name: member.name.clone(),
                email: member.email.clone(),
                role: member.role,
                invited: member.invited,
                finance: member.finance && member.role != WorkspaceRole::Guest,
                archived: member.status == MembershipStatus::Archived,
                project_role: self
                    .selected
                    .and_then(|project| model.project_role(project, member.user)),
            })
            .collect();
        people.sort_by_cached_key(|person| {
            (
                person.archived,
                std::cmp::Reverse(person.role),
                person.name.to_lowercase(),
            )
        });
        people
    }

    fn focused_person(&self, window: &Window) -> Option<UserId> {
        let people = self.people.as_ref()?;
        people
            .rows
            .iter()
            .find(|(_, focus)| focus.is_focused(window))
            .map(|(user, _)| *user)
    }

    fn focus_person(&mut self, user: UserId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(people) = &mut self.people else {
            return;
        };
        people
            .rows
            .entry(user)
            .or_insert_with(|| cx.focus_handle().tab_stop(true))
            .focus(window, cx);
    }

    /// J/K and ↑/↓ on the People screen.
    pub(super) fn step_person(&mut self, rows: isize, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .people
            .as_ref()
            .is_some_and(|people| people.section != Section::Members)
        {
            return;
        }
        let shown = self.people_shown();
        let at = self
            .focused_person(window)
            .and_then(|user| shown.iter().position(|person| person.user == user));
        let next = match at {
            Some(at) => at
                .saturating_add_signed(rows)
                .min(shown.len().saturating_sub(1)),
            None => 0,
        };
        if let Some(person) = shown.get(next) {
            self.focus_person(person.user, window, cx);
        }
    }

    /// Sets the starting role of the invite being typed.
    pub(super) fn set_invite_role(&mut self, role: WorkspaceRole) {
        if let Some(invite) = self
            .people
            .as_mut()
            .and_then(|people| people.invite.as_mut())
        {
            invite.role = role;
        }
    }

    /// The role chip's click: which role the invite starts with.
    fn pick_invite_role(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(actor) = self.engine.model().actor(None) else {
            return;
        };
        let choices: Vec<Choice> = ROLES
            .iter()
            .filter(|(role, ..)| can_manage_member(&actor, None, *role, actor.user))
            .map(|&(role, label, detail)| Choice {
                label: label.into(),
                value: Value::Role(role),
                icon: None,
                detail: Some(detail),
            })
            .collect();
        if choices.len() < 2 {
            return self.show_toast("Only owners pick the role of an invite.", cx);
        }
        self.show_picker(Aim::InviteRole, window, cx, |window, cx| {
            Picker::new("Invite as", choices, None, window, cx)
        });
    }

    fn may_invite(&self) -> bool {
        self.engine
            .model()
            .actor(None)
            .is_some_and(|actor| can_invite(&actor))
    }

    fn start_invite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.may_invite() {
            return self.show_toast("Only admins and owners invite people.", cx);
        }
        self.open_people(window, cx);
        let name = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Name (optional): taken from the email")
        });
        let email = cx.new(|cx| InputState::new(window, cx).placeholder("name@company.com"));
        email.update(cx, |email, cx| email.focus(window, cx));

        let events = [
            cx.subscribe_in(&name, window, enter_invite),
            cx.subscribe_in(&email, window, enter_invite),
        ];
        if let Some(people) = &mut self.people {
            people.invite = Some(Invite {
                name,
                email,
                role: WorkspaceRole::Member,
                role_focus: cx.focus_handle().tab_stop(true),
                _events: events,
            });
        }
        cx.notify();
    }

    fn send_invite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(invite) = self
            .people
            .as_ref()
            .and_then(|people| people.invite.as_ref())
        else {
            return;
        };
        let typed = invite.email.read(cx).value().to_string();
        let named = invite.name.read(cx).value().to_string();
        let role = invite.role;
        let Ok(email) = invite_email(&typed) else {
            return self.show_toast("Type an email address, like dana@example.com.", cx);
        };
        let existing = self
            .engine
            .model()
            .members()
            .find(|member| member.email == email)
            .map(|member| (member.user, member.name.clone(), member.status));
        if let Some((user, name, status)) = existing {
            self.close_invite();
            self.focus_person(user, window, cx);
            let text = if status == MembershipStatus::Archived {
                format!("{name} is archived. Shift+Delete restores them.")
            } else {
                format!("{name} is already in this workspace.")
            };
            return self.show_toast(text, cx);
        }
        if !self.can_write(cx) {
            return;
        }
        let user = UserId::from_uuid(Uuid::now_v7());
        let op = Op::InviteMember {
            user,
            name: invitee_name(&named, &email),
            email: email.clone(),
            role,
        };
        if self.mutate(op, cx) {
            self.close_invite();
            self.focus_person(user, window, cx);
            self.show_toast(format!("Invited {email}. Shift+C copies an invite."), cx);
        }
    }

    /// R: the focused member's workspace role.
    fn pick_role(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(user) = self.focused_person(window) else {
            return self.show_toast("Pick someone first: J and K move through the list.", cx);
        };
        let model = self.engine.model();
        let (Some(actor), Some(member)) = (model.actor(None), model.member(user)) else {
            return;
        };
        let current = member.role;
        let choices: Vec<Choice> = ROLES
            .iter()
            .filter(|(role, ..)| {
                *role == current || can_manage_member(&actor, Some(current), *role, user)
            })
            .map(|&(role, label, detail)| Choice {
                label: label.into(),
                value: Value::Role(role),
                icon: None,
                detail: Some(detail),
            })
            .collect();
        let refusal = (choices.len() < 2).then(|| {
            if user == actor.user {
                "You can't change your own role.".to_owned()
            } else {
                format!("You can't change {}'s role.", member.name)
            }
        });
        drop(model);
        if let Some(refusal) = refusal {
            return self.show_toast(refusal, cx);
        }
        self.show_picker(Aim::Member(user), window, cx, |window, cx| {
            Picker::new("Role", choices, Value::Role(current), window, cx)
        });
    }

    /// Shift+R: the focused member's role in the open project.
    fn pick_project_role(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(user) = self.focused_person(window) else {
            return self.show_toast("Pick someone first: J and K move through the list.", cx);
        };
        let Some(project) = self.selected else {
            return self.show_toast("Open a project first to set roles in it.", cx);
        };
        let model = self.engine.model();
        let (Some(actor), Some(member), Some(row)) = (
            model.actor(Some(project)),
            model.member(user),
            model.project(project),
        ) else {
            return;
        };
        let current = model.project_role(project, user);
        let choices: Vec<Choice> = PROJECT_ROLES
            .iter()
            .filter(|(role, ..)| {
                *role == current || can_set_project_role(&actor, member.role, *role)
            })
            .map(|&(role, label, detail)| Choice {
                label: label.into(),
                value: Value::ProjectRole(role),
                icon: None,
                detail: Some(detail),
            })
            .collect();
        let name = row.name.clone();
        drop(model);
        if choices.len() < 2 {
            return self.show_toast(
                format!("Only admins and the lead change roles in {name}."),
                cx,
            );
        }
        let title = format!("Role in {name}");
        self.show_picker(
            Aim::ProjectMember(project, user),
            window,
            cx,
            |window, cx| Picker::new(title, choices, Value::ProjectRole(current), window, cx),
        );
    }

    pub(super) fn set_person_role(&mut self, user: UserId, value: Value, cx: &mut Context<Self>) {
        let Value::Role(role) = value else {
            return;
        };
        if self
            .engine
            .model()
            .member(user)
            .is_some_and(|m| m.role != role)
        {
            self.edit(vec![Op::SetMemberRole { user, role }], cx);
        }
    }

    pub(super) fn set_person_project_role(
        &mut self,
        project: ProjectId,
        user: UserId,
        value: Value,
        cx: &mut Context<Self>,
    ) {
        let Value::ProjectRole(role) = value else {
            return;
        };
        if self.engine.model().project_role(project, user) != role {
            self.edit(
                vec![Op::SetProjectRole {
                    project,
                    user,
                    role,
                }],
                cx,
            );
        }
    }

    /// Shift+Delete: archives the focused member, or restores an archived one.
    fn toggle_archived(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(user) = self.focused_person(window) else {
            return self.show_toast("Pick someone first: J and K move through the list.", cx);
        };
        let model = self.engine.model();
        let (Some(actor), Some(member)) = (model.actor(None), model.member(user)) else {
            return;
        };
        let (name, role) = (member.name.clone(), member.role);
        let archived = member.status == MembershipStatus::Archived;
        let allowed = can_manage_member(&actor, Some(role), role, user);
        let own = user == actor.user;
        drop(model);
        if !allowed {
            return self.show_toast(
                if own {
                    "You can't archive yourself."
                } else {
                    "Only admins archive members, and only owners archive owners."
                },
                cx,
            );
        }
        let op = Op::ArchiveMember {
            user,
            archived: !archived,
        };
        if let Some(step) = self.edit(vec![op], cx) {
            let done = if archived { "Restored" } else { "Archived" };
            self.show_undo(format!("{done} {name}."), step, cx);
        }
    }

    /// F: gives or takes the focused member's finance access, with Undo.
    fn toggle_finance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(user) = self.focused_person(window) else {
            return self.show_toast("Pick someone first: J and K move through the list.", cx);
        };
        let model = self.engine.model();
        let (Some(actor), Some(member)) = (model.actor(None), model.member(user)) else {
            return;
        };
        let (name, on) = (member.name.clone(), !member.finance);
        let denied = finance_denied(&actor, member.role, user, on);
        drop(model);
        if let Some(denied) = denied {
            return self.show_toast(
                match denied {
                    FinanceDenied::NotFinanceAdmin => {
                        "Only admins with finance access give or take it."
                    }
                    FinanceDenied::Own => {
                        "Nobody changes their own finance access, so one finance admin always \
                         remains."
                    }
                    FinanceDenied::Guest => "Guests never see money.",
                    FinanceDenied::Owner => "Only owners change an owner's finance access.",
                },
                cx,
            );
        }
        if let Some(step) = self.edit(vec![Op::SetFinanceAccess { user, on }], cx) {
            let done = if on {
                format!("{name} now sees rates, costs and money budgets.")
            } else {
                format!("{name} no longer sees money.")
            };
            self.show_undo(done, step, cx);
        }
    }

    /// Shift+C: a message to send someone invited, since Loomis sends no email yet.
    fn copy_invite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(user) = self.focused_person(window) else {
            return self.show_toast("Pick someone first: J and K move through the list.", cx);
        };
        let Some((name, email, invited)) = self
            .engine
            .model()
            .member(user)
            .map(|m| (m.name.clone(), m.email.clone(), m.invited))
        else {
            return;
        };
        if !invited {
            return self.show_toast(format!("{name} has already joined."), cx);
        }
        let text = format!(
            "You're invited to {} on Loomis. Install Loomis and sign in with {email}.",
            self.title
        );
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.show_toast(format!("Copied an invite for {email}."), cx);
    }
}

/// The settings page in place of the issues, when open: its sections on the left, the picked one
/// on the right.
pub(super) fn render(
    this: &mut Workspace,
    _: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    this.people.as_ref()?;
    let p = theme::palette(cx);
    let shown = this.people_shown();
    let (project, zone, currency) = {
        let model = this.engine.model();
        let project = this
            .selected
            .and_then(|id| model.project(id).map(|p| p.name.clone()));
        let currency = model.finance().then(|| {
            model
                .currency()
                .map_or_else(|| "Not set".to_owned(), |c| c.to_string())
        });
        (project, model.time_zone().to_owned(), currency)
    };
    let may_invite = this.may_invite();
    let may_rates = this.may_rates();
    let title = this.title.clone();
    let people = this.people.as_mut()?;
    let section = people.section;
    let invite = people.invite.as_ref().map(|invite| {
        (
            invite.name.clone(),
            invite.email.clone(),
            invite.role,
            invite.role_focus.clone(),
        )
    });
    let screen_focus = people.focus.clone();
    let tabs = people.tabs.clone();
    let [invite_button, zone_button, currency_button, theme_button] = people.buttons.clone();
    let body = match section {
        Section::Members => {
            let rows: Vec<AnyElement> = shown
                .iter()
                .map(|person| {
                    let focus = people
                        .rows
                        .entry(person.user)
                        .or_insert_with(|| cx.focus_handle().tab_stop(true))
                        .clone();
                    row(person, project.as_deref(), &focus, &p, cx)
                })
                .collect();
            members(
                &shown,
                rows,
                (may_invite, &zone, project.as_deref()),
                (invite, &invite_button),
                &p,
                cx,
            )
        }
        Section::General => general(
            &title,
            &zone,
            currency.map(|code| (code, may_rates)),
            [&zone_button, &currency_button, &theme_button],
            &p,
        ),
        Section::Shortcuts => shortcuts(&p),
    };
    Some(
        div()
            .id("people")
            .key_context("People")
            .track_focus(&screen_focus)
            .role(Role::Region)
            .aria_label("People")
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .rounded(px(8.))
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .child(nav(
                section,
                shown.iter().filter(|person| !person.archived).count(),
                &tabs,
                &p,
                cx,
            ))
            .child(
                div()
                    .id("settings-page")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .px(px(36.))
                    .pt(px(28.))
                    .pb(px(28.))
                    .child(body),
            )
            .into_any_element(),
    )
}

impl Workspace {
    fn show_section(&mut self, section: Section, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(people) = &mut self.people {
            people.section = section;
            if section == Section::General {
                people.tabs[0].focus(window, cx);
            }
        }
        if section == Section::Members {
            self.focus_first_person(window, cx);
        }
        if self.people.is_some() {
            cx.notify();
        }
    }
}

/// Settings' own sections: General, Members and Shortcuts.
fn nav(
    section: Section,
    count: usize,
    tabs: &[FocusHandle; 3],
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let item = |id: &'static str, name: &'static str, glyph: Icon, at: Section, focus| {
        let current = section == at;
        control(id, Role::Tab, name, focus, p)
            .debug_selector(move || id.to_owned())
            .aria_selected(current)
            .h(px(34.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(10.))
            .text_size(px(13.5))
            .when(current, |item| {
                item.bg(p.active).font_weight(FontWeight::MEDIUM)
            })
            .text_color(if current { p.text } else { p.text_2 })
            .on_click(cx.listener(move |this, _, window, cx| this.show_section(at, window, cx)))
            .child(ui::icon(
                glyph,
                15.,
                if current { p.text } else { p.text_muted },
            ))
            .child(div().flex_1().child(name))
    };
    let [general, members, keys] = tabs;
    div()
        .w(px(230.))
        .flex_none()
        .h_full()
        .border_r_1()
        .border_color(p.border)
        .px(px(14.))
        .pt(px(28.))
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(
            div()
                .id("settings-title")
                .role(Role::Heading)
                .aria_label("Settings")
                .px(px(10.))
                .pb(px(18.))
                .text_size(px(20.))
                .font_weight(FontWeight::SEMIBOLD)
                .child("Settings"),
        )
        .child(
            div()
                .px(px(10.))
                .pb(px(6.))
                .text_size(px(12.))
                .text_color(p.text_muted)
                .child("Workspace"),
        )
        .child(
            div()
                .id("settings-sections")
                .role(Role::TabList)
                .aria_label("Settings")
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(item(
                    "settings-general",
                    "General",
                    Icon::Settings,
                    Section::General,
                    general,
                ))
                .child(
                    item(
                        "settings-members",
                        "Members",
                        Icon::UserPlus,
                        Section::Members,
                        members,
                    )
                    .child(ui::count(count, p)),
                )
                .child(item(
                    "settings-shortcuts",
                    "Shortcuts",
                    Icon::Keyboard,
                    Section::Shortcuts,
                    keys,
                )),
        )
}

/// Every command Ctrl+K lists, with the keys that run it.
fn shortcuts(p: &theme::Palette) -> Div {
    let listed = commands::COMMANDS.iter().filter(|command| command.listed);
    div()
        .flex()
        .flex_col()
        .child(section_head(
            "Keyboard shortcuts",
            div()
                .text_size(px(13.))
                .text_color(p.text_muted)
                .child("Every key Loomis answers to. Ctrl+K finds any command by name."),
            None,
        ))
        .child(
            div()
                .rounded(px(12.))
                .border_1()
                .border_color(p.card_border)
                .bg(p.card)
                .overflow_hidden()
                .flex()
                .flex_col()
                .children(listed.map(|command| shortcut_row(command, p))),
        )
}

/// One command's name, and its first key as keycaps.
fn shortcut_row(command: &commands::Command, p: &theme::Palette) -> Div {
    div()
        .min_h(px(42.))
        .px(px(16.))
        .flex()
        .items_center()
        .gap(px(12.))
        .border_b_1()
        .border_color(p.card_border)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(13.5))
                .child(command.name),
        )
        .children(
            command
                .keys
                .first()
                .map(|keys| ui::kbd(commands::key_label(keys), p)),
        )
}

/// A section's title, its line, and an action on the right.
fn section_head(title: &'static str, line: Div, action: Option<ui::Button>) -> Div {
    div()
        .pb(px(20.))
        .flex()
        .items_start()
        .justify_between()
        .gap(px(16.))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .text_size(px(22.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(line),
        )
        .children(action)
}

/// Everyone in the workspace as a table: who, role, finance access and status.
fn members(
    shown: &[Person],
    rows: Vec<AnyElement>,
    (may_invite, zone, project): (bool, &str, Option<&str>),
    (invite, invite_button): (Option<InviteRow>, &FocusHandle),
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let active = shown
        .iter()
        .filter(|person| !person.archived && !person.invited)
        .count();
    let invited = shown.iter().filter(|person| person.invited).count();
    let days = format!("Days count in {zone}");
    let line = div()
        .flex()
        .flex_wrap()
        .gap(px(6.))
        .text_size(px(13.))
        .text_color(p.text_muted)
        .child(format!(
            "{active} active, {invited} invited. Finance access shows rates, costs and budgets."
        ))
        .child(
            div()
                .id("people-zone")
                .role(Role::Label)
                .aria_label(days.clone())
                .text_color(p.text_faint)
                .child(days),
        );
    let action = may_invite.then(|| {
        ui::primary("people-invite", "Invite people", invite_button, p)
            .on_click(cx.listener(|this, _, window, cx| this.start_invite(window, cx)))
            .child(ui::icon(Icon::Plus, 14., p.on_primary))
            .child("Invite people")
    });
    let alone = shown.len() < 2;
    div()
        .flex()
        .flex_col()
        .child(section_head("Members", line, action))
        .when_some(invite, |page, invite| {
            page.child(invite_bar(&invite, p, cx))
        })
        .child(table(rows, project, p))
        .when(alone, |page| {
            let text = "Only you so far.";
            page.child(
                div()
                    .id("people-empty")
                    .role(Role::Label)
                    .aria_label(text)
                    .pt(px(14.))
                    .text_size(px(13.))
                    .text_color(p.text_muted)
                    .child(text),
            )
        })
}

/// The members' card: column names over the rows.
fn table(rows: Vec<AnyElement>, project: Option<&str>, p: &theme::Palette) -> Div {
    let heading = |text: String, width: Option<f32>| {
        let cell = div()
            .text_size(px(12.))
            .text_color(p.text_muted)
            .child(text);
        match width {
            Some(width) => cell.w(px(width)).flex_none(),
            None => cell.flex_1().min_w(px(MEMBER)),
        }
    };
    div()
        .rounded(px(12.))
        .border_1()
        .border_color(p.card_border)
        .bg(p.card)
        .overflow_hidden()
        .w_full()
        .flex()
        .flex_col()
        .child(
            div()
                .h(px(40.))
                .px(px(16.))
                .flex()
                .items_center()
                .gap(px(12.))
                .border_b_1()
                .border_color(p.card_border)
                .child(heading("Member".to_owned(), None))
                .when_some(project, |row, project| {
                    row.child(heading(format!("In {project}"), Some(PROJECT)))
                })
                .child(heading("Role".to_owned(), Some(ROLE)))
                .child(heading("Finance access".to_owned(), Some(FINANCE)))
                .child(heading("Status".to_owned(), Some(STATUS))),
        )
        .child(
            div()
                .id("people-rows")
                .role(Role::List)
                .aria_label("Members")
                .flex()
                .flex_col()
                .children(rows),
        )
}

fn invite_bar(
    (name, email, role, role_focus): &InviteRow,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    div()
        .pb(px(14.))
        .flex()
        .items_center()
        .gap_2()
        .child(div().text_color(p.text_muted).child("Invite"))
        .child(div().w(px(190.)).child(Input::new(name).aria_label("Name")))
        .child(
            div()
                .w(px(250.))
                .child(Input::new(email).aria_label("Email")),
        )
        .child(
            control(
                "invite-role",
                Role::Button,
                format!("Invite as {}", role_label(*role)),
                role_focus,
                p,
            )
            .h(px(28.))
            .px_2()
            .on_click(cx.listener(|this, _, window, cx| this.pick_invite_role(window, cx)))
            .child(format!("As {}", role_label(*role))),
        )
        .child(
            Button::new("invite-cancel")
                .debug_selector(|| "invite-cancel".to_owned())
                .label("Cancel")
                .outline()
                .small()
                .tab_stop(false)
                .on_click(|_, window, cx| window.dispatch_action(Box::new(super::Dismiss), cx)),
        )
        .child(
            Button::new("invite-send")
                .debug_selector(|| "invite-send".to_owned())
                .label("Send invite")
                .primary()
                .small()
                .tab_stop(false)
                .on_click(cx.listener(|this, _, window, cx| this.send_invite(window, cx))),
        )
}

const PROJECT: f32 = 90.;
const ROLE: f32 = 96.;
const FINANCE: f32 = 96.;
const STATUS: f32 = 88.;
/// The member's avatar and name never get less than this, however narrow the page.
const MEMBER: f32 = 130.;

/// One member: avatar, name and email, project role, role, finance access and status.
fn row(
    person: &Person,
    project: Option<&str>,
    focus: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let user = person.user;
    let (status, colour) = if person.archived {
        ("Archived", p.text_faint)
    } else if person.invited {
        ("Invited", p.warn)
    } else {
        ("Active", theme::LIVE)
    };
    control(
        user.as_uuid(),
        Role::ListItem,
        person.label(project),
        focus,
        p,
    )
    .min_h(px(58.))
    .px(px(16.))
    .rounded_none()
    .border_b_1()
    .border_color(p.card_border)
    .flex()
    .items_center()
    .gap(px(12.))
    .when(person.archived, |row| row.opacity(0.6))
    .on_click(cx.listener(move |this, _, window, cx| this.focus_person(user, window, cx)))
    .child(
        div()
            .flex_1()
            .min_w(px(MEMBER))
            .flex()
            .items_center()
            .gap(px(12.))
            .child(ui::avatar(&person.name, 32., false, p))
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::MEDIUM)
                            .child(person.name.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .font_family(theme::MONO)
                            .text_size(px(11.5))
                            .text_color(p.text_muted)
                            .child(person.email.clone()),
                    ),
            ),
    )
    .when(project.is_some(), |row| {
        row.child(
            div()
                .w(px(PROJECT))
                .flex_none()
                .text_size(px(12.5))
                .text_color(p.text_2)
                .child(
                    person
                        .project_role
                        .map_or("Not in project", project_role_label),
                ),
        )
    })
    .child(
        div()
            .w(px(ROLE))
            .flex_none()
            .flex()
            .child(role_button(person, p, cx)),
    )
    .child(
        div()
            .w(px(FINANCE))
            .flex_none()
            .flex()
            .child(finance_switch(person, p, cx)),
    )
    .child(
        div()
            .w(px(STATUS))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.))
            .text_size(px(12.5))
            .text_color(colour)
            .child(div().size(px(6.)).rounded_full().bg(colour))
            .child(status),
    )
    .into_any_element()
}

/// A member's role as a small menu button; R does the same on the picked row.
fn role_button(person: &Person, p: &theme::Palette, cx: &mut Context<Workspace>) -> Stateful<Div> {
    let user = person.user;
    let id = SharedString::from(format!("role-{}", user.as_uuid()));
    div()
        .id(id.clone())
        .role(Role::Button)
        .aria_label(format!("Role, {}", role_label(person.role)))
        .h(px(28.))
        .px(px(10.))
        .rounded(px(7.))
        .border_1()
        .border_color(p.border_strong)
        .bg(p.control)
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(12.5))
        .cursor_pointer()
        .relative()
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            this.focus_person(user, window, cx);
            this.pick_role(window, cx);
        }))
        .child(ui::hover_fill(
            (ElementId::from(id), "fill"),
            7.,
            p.hover.opacity(0.),
            p.hover,
        ))
        .child(role_label(person.role))
        .child(ui::icon(Icon::ChevronDown, 12., p.text_muted))
}

/// A member's finance access as a switch; F does the same on the picked row.
fn finance_switch(
    person: &Person,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let user = person.user;
    let guest = person.role == WorkspaceRole::Guest;
    // Guests never see money: the switch stays pressable so the refusal can say why.
    div()
        .w(px(34.))
        .when(guest, |cell| cell.opacity(0.4))
        .child(
            Switch::new(SharedString::from(format!("finance-{}", user.as_uuid())))
            .checked(person.finance)
            .color(p.accent)
            .accessibility_label("Finance access")
            // The row is the Tab stop; F switches it from the keyboard.
            .tab_stop(false)
            .on_click(cx.listener(move |this, _: &bool, window, cx| {
                cx.stop_propagation();
                this.focus_person(user, window, cx);
                this.toggle_finance(window, cx);
            })),
        )
}

/// One line of General: what it is, its value, and optionally a button to change it.
fn setting(name: &'static str, value: String, p: &theme::Palette) -> Div {
    div()
        .min_h(px(58.))
        .px(px(16.))
        .flex()
        .items_center()
        .gap(px(12.))
        .border_b_1()
        .border_color(p.card_border)
        .child(
            div()
                .w(px(180.))
                .flex_none()
                .text_size(px(13.))
                .text_color(p.text_muted)
                .child(name),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(13.5))
                .child(value),
        )
}

/// A small outlined button that runs `action`.
fn change(
    id: &'static str,
    label: &'static str,
    text: &'static str,
    action: fn() -> Box<dyn gpui_kit::Action>,
    focus: &FocusHandle,
    p: &theme::Palette,
) -> Stateful<Div> {
    let ring = p.accent_text;
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .role(Role::Button)
        .aria_label(label)
        .h(px(30.))
        .px(px(12.))
        .rounded(px(8.))
        .border_1()
        .border_color(p.border_strong)
        .bg(p.control)
        .flex()
        .items_center()
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .relative()
        .track_focus(focus)
        .focus_visible(move |style| style.border_color(ring))
        .on_click(move |_, window, cx| window.dispatch_action(action(), cx))
        .child(ui::hover_fill(
            (ElementId::from(id), "fill"),
            8.,
            p.hover.opacity(0.),
            p.hover,
        ))
        .child(text)
}

/// The workspace's name, time zone, currency (finance members) and the theme.
fn general(
    title: &SharedString,
    zone: &str,
    currency: Option<(String, bool)>,
    [zone_button, currency_button, theme_button]: [&FocusHandle; 3],
    p: &theme::Palette,
) -> Div {
    let theme_name = match p.mode {
        theme::Mode::Dark => "Dark",
        theme::Mode::Light => "Light",
    };
    div()
        .flex()
        .flex_col()
        .child(section_head(
            "General",
            div()
                .text_size(px(13.))
                .text_color(p.text_muted)
                .child("How this workspace counts days and money, and how Loomis looks."),
            None,
        ))
        .child(
            div()
                .rounded(px(12.))
                .border_1()
                .border_color(p.card_border)
                .bg(p.card)
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(setting("Workspace", title.to_string(), p))
                .child(
                    setting("Time zone", format!("Days count in {zone}"), p).child(change(
                        "settings-zone",
                        "Change the time zone, Shift+Z",
                        "Change",
                        || Box::new(ChangeTimeZone),
                        zone_button,
                        p,
                    )),
                )
                .children(currency.map(|(code, may_change)| {
                    setting("Currency", code, p).when(may_change, |line| {
                        line.child(change(
                            "settings-currency",
                            "Change the currency",
                            "Change",
                            || Box::new(ChangeCurrency),
                            currency_button,
                            p,
                        ))
                    })
                }))
                .child(
                    setting("Appearance", theme_name.to_owned(), p).child(change(
                        "settings-theme",
                        "Switch light or dark, Ctrl+Shift+L",
                        "Switch",
                        || Box::new(ToggleTheme),
                        theme_button,
                        p,
                    )),
                ),
        )
}
