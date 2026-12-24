//! Settings, opened on its Members (Ctrl+Shift+M): everyone in the workspace with their role and
//! invite state (`people/members.rs`), the company calendar (`people/calendar.rs`) and the other sections
//! (`people/sections.rs`). Admins
//! invite by email (I), change roles (R, Shift+R) and archive (Shift+Delete); anyone copies an
//! invite (Shift+C). Who may do what comes from `domain`.
mod calendar;
mod members;
mod sections;

use std::collections::HashMap;

use crate::scale::px;
use domain::{
    FinanceDenied, Held, MembershipStatus, ProjectId, ProjectRole, RoleKind, UserId, WorkspaceRole,
    can_change_role, can_invite, can_manage_member, can_set_project_role, finance_denied,
    invite_email, invitee_name,
};
use gpui_kit::{
    AnyElement, ClipboardItem, Div, Entity, FocusHandle, Focusable as _, FontWeight, Role,
    ScrollHandle, Stateful, Subscription, Window,
    component::input::{InputEvent, InputState},
    div,
    prelude::*,
};
use protocol::Op;
use uuid::Uuid;

use super::{
    ArchivePerson, ChangeProjectRole, ChangeRole, CopyInvite, Dismiss, InvitePeople, OpenPeople,
    ToggleFinance, Workspace,
    panel::Aim,
    picker::{Choice, Picker, Value},
};
use crate::{icons::Icon, motion, theme, ui::tokens};
use members::RoleMenu;

pub(super) struct People {
    /// The screen itself, focused while no row can be, so its keys still work.
    pub(super) focus: FocusHandle,
    pub(super) scroll: ScrollHandle,
    rows: HashMap<UserId, FocusHandle>,
    invite: Option<Invite>,
    /// The settings section shown.
    section: Section,
    /// The section list's rows, by [`Section::at`].
    tabs: [FocusHandle; 6],
    /// Invite people.
    invite_button: FocusHandle,
    menu: Option<RoleMenu>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    General,
    Members,
    Roles,
    Rates,
    Integrations,
    Shortcuts,
}

impl Section {
    const ALL: [Self; 6] = [
        Self::General,
        Self::Members,
        Self::Roles,
        Self::Rates,
        Self::Integrations,
        Self::Shortcuts,
    ];

    const fn at(self) -> usize {
        match self {
            Self::General => 0,
            Self::Members => 1,
            Self::Roles => 2,
            Self::Rates => 3,
            Self::Integrations => 4,
            Self::Shortcuts => 5,
        }
    }

    /// Its row's id, name and icon (`Settings.dc.html:226-233`).
    const fn look(self) -> (&'static str, &'static str, Icon) {
        match self {
            Self::General => ("settings-general", "General", Icon::NavGeneral),
            Self::Members => ("settings-members", "Members", Icon::NavMembers),
            Self::Roles => ("settings-roles", "Roles and access", Icon::NavRoles),
            Self::Rates => ("settings-rates", "Rates", Icon::NavRates),
            Self::Integrations => (
                "settings-integrations",
                "Integrations",
                Icon::NavIntegrations,
            ),
            Self::Shortcuts => ("settings-shortcuts", "Shortcuts", Icon::Keyboard),
        }
    }
}

/// Enter in either invite field sends it; typing takes the error away.
fn enter_invite(
    this: &mut Workspace,
    _: &Entity<InputState>,
    event: &InputEvent,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    match event {
        InputEvent::PressEnter { .. } => this.send_invite(window, cx),
        InputEvent::Change => {
            if let Some(invite) = this
                .people
                .as_mut()
                .and_then(|people| people.invite.as_mut())
            {
                invite.wrong = false;
            }
            cx.notify();
        }
        InputEvent::Focus | InputEvent::Blur => {}
    }
}

/// An invite being typed: a name (optional), the email and the starting role.
struct Invite {
    name: Entity<InputState>,
    email: Entity<InputState>,
    role: WorkspaceRole,
    /// The role radios' focus: Admin, Member, Guest.
    roles: [FocusHandle; 3],
    /// Sent with an email that is not one.
    wrong: bool,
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

fn built_in(role: WorkspaceRole) -> Held {
    Held::built_in(RoleKind::of(role))
}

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
                scroll: ScrollHandle::new(),
                rows: HashMap::new(),
                invite: None,
                section: Section::Members,
                tabs: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
                invite_button: cx.focus_handle().tab_stop(true),
                menu: None,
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
    fn set_invite_role(&mut self, role: WorkspaceRole) {
        if let Some(invite) = self
            .people
            .as_mut()
            .and_then(|people| people.invite.as_mut())
        {
            invite.role = role;
        }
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
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Name (optional)"));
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
                roles: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
                wrong: false,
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
            if let Some(invite) = self
                .people
                .as_mut()
                .and_then(|people| people.invite.as_mut())
            {
                invite.wrong = true;
                // Back to the field, so that what is typed next corrects it.
                invite.email.focus_handle(cx).focus(window, cx);
            }
            cx.notify();
            return;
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
        let held = model.held(member);
        let choices: Vec<Choice> = ROLES
            .iter()
            .filter(|(role, ..)| {
                *role == current || can_change_role(&actor, &held, &built_in(*role), user)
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
        let kind = model.held(member).kind;
        let choices: Vec<Choice> = PROJECT_ROLES
            .iter()
            .filter(|(role, ..)| *role == current || can_set_project_role(&actor, kind, *role))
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
        if let Value::Role(role) = value {
            self.give_role(user, role, cx);
        }
    }

    /// Gives `user` the workspace role `role`, with Undo.
    fn give_role(&mut self, user: UserId, role: WorkspaceRole, cx: &mut Context<Self>) {
        let name = self
            .engine
            .model()
            .member(user)
            .filter(|member| member.role != role)
            .map(|member| member.name.clone());
        let Some(name) = name else {
            return;
        };
        if let Some(step) = self.edit(vec![Op::SetMemberRole { user, role }], cx) {
            self.show_undo(format!("{name} is now {}", role_label(role)), step, cx);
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
        let name = member.name.clone();
        let archived = member.status == MembershipStatus::Archived;
        let allowed = can_manage_member(&actor, &model.held(member), user);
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
        let denied = finance_denied(&actor, &model.held(member), user);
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
                    FinanceDenied::Always => "Their role always has finance access.",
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

impl Workspace {
    fn show_section(&mut self, section: Section, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(people) = &mut self.people {
            people.section = section;
            people.menu = None;
            if section != Section::Members {
                people.invite = None;
            }
            people.tabs[section.at()].focus(window, cx);
        }
        if section == Section::Members {
            self.focus_first_person(window, cx);
        }
        cx.notify();
    }
}

/// A black (or, in dark, white) button (`Settings.dc.html:51`). The caller adds its padding,
/// focus, click and text.
fn primary(
    id: &'static str,
    label: &'static str,
    height: f32,
    page: &tokens::PageColors,
) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .role(Role::Button)
        .aria_label(label)
        .flex_none()
        .h(px(height))
        .rounded(px(10.))
        .border_1()
        .border_color(page.pri)
        .bg(page.pri)
        .text_color(page.onpri)
        .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
        .flex()
        .items_center()
        .cursor_pointer()
        .whitespace_nowrap()
        .text_size(px(14.))
        .font_weight(FontWeight::MEDIUM)
}

/// The settings page in place of the issues, when open: its sections on the left, the picked one
/// on the right.
pub(super) fn render(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    this.people.as_ref()?;
    let p = theme::palette(cx);
    let page = tokens::page(p.mode);
    let shown = this.people_shown();
    let finance = this.engine.model().finance();
    let people = this.people.as_mut()?;
    // Rates leave with the finance access that showed them.
    if people.section == Section::Rates && !finance {
        people.section = Section::General;
    }
    for person in &shown {
        people
            .rows
            .entry(person.user)
            .or_insert_with(|| cx.focus_handle().tab_stop(true));
    }
    let section = people.section;
    let focus = people.focus.clone();
    let scroll = people.scroll.clone();
    let body = match section {
        Section::General => {
            sections::general(this, p.mode).child(calendar::section(this, &page, cx))
        }
        Section::Members => members::render(this, &shown, &p, window, cx)?,
        Section::Roles => sections::roles(&page),
        Section::Rates => sections::rates(this, &page),
        Section::Integrations => sections::integrations(this, &page, cx),
        Section::Shortcuts => sections::shortcuts(&p),
    };
    let count = shown.iter().filter(|person| !person.archived).count();
    // The design's page (`Settings.dc.html:108`) puts its sections in a row on top from here down.
    let narrow = this.page_width(window) <= 760.;
    let nav = nav(this, section, (count, finance), narrow, &page, cx)?;
    let (side, top, bottom) = if narrow {
        (16., 20., 40.)
    } else {
        (36., 28., 40.)
    };
    Some(
        div()
            .id("people")
            .key_context("People")
            .track_focus(&focus)
            .role(Role::Region)
            .aria_label("People")
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .when(narrow, Styled::flex_col)
            .bg(page.bg)
            .text_color(page.tx)
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| {
                if !this.close_role_menu(window, cx) {
                    cx.propagate();
                }
            }))
            .child(nav)
            .child(
                div()
                    .id("settings-page")
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .when(!narrow, Styled::h_full)
                    .debug_selector(|| "settings-page".to_owned())
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .child(
                        div()
                            .max_w(px(1040.))
                            .px(px(side))
                            .pt(px(top))
                            .pb(px(bottom))
                            .child(motion::rise_over(
                                ("settings-in", section.at()),
                                body,
                                0,
                                350,
                            )),
                    ),
            )
            .into_any_element(),
    )
}

/// The section list (`Settings.dc.html:34-45`): the design's, but Plan and billing, which Loomis
/// does not have, and with the app's Shortcuts last.
fn nav(
    this: &Workspace,
    section: Section,
    (count, finance): (usize, bool),
    narrow: bool,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let tabs = &this.people.as_ref()?.tabs;
    let items = Section::ALL
        .into_iter()
        .filter(|at| *at != Section::Rates || finance)
        .map(|at| {
            let (id, name, icon) = at.look();
            sections::section_item(id, (name, icon), at == section, page)
                .track_focus(&tabs[at.at()])
                .on_click(cx.listener(move |this, _, window, cx| this.show_section(at, window, cx)))
                .when(at == Section::Members, |item| {
                    item.child(sections::section_count(count, page))
                })
        });
    let list = div()
        .id("settings-sections")
        .debug_selector(|| "settings-sections".to_owned())
        .role(Role::TabList)
        .aria_label("Settings")
        .flex()
        .gap(px(2.));
    if narrow {
        let row = list
            .flex_none()
            .w_full()
            .px(px(12.))
            .py(px(10.))
            .border_b_1()
            .border_color(page.b1)
            .bg(page.thead)
            .overflow_x_scroll()
            .children(items.map(Styled::flex_none));
        return Some(row.into_any_element());
    }
    Some(
        div()
            .w(px(220.))
            .flex_none()
            .h_full()
            .border_r_1()
            .border_color(page.b1)
            .bg(page.thead)
            .px(px(12.))
            .py(px(22.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .id("settings-title")
                    .role(Role::Heading)
                    .aria_label("Settings")
                    .px(px(10.))
                    .pb(px(12.))
                    .text_size(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Settings"),
            )
            .child(
                div()
                    .px(px(10.))
                    .pt(px(8.))
                    .pb(px(4.))
                    .text_size(px(11.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(page.mu2)
                    .child("Workspace"),
            )
            .child(list.flex_col().children(items))
            .into_any_element(),
    )
}
