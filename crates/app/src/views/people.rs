//! People (Ctrl+Shift+M): everyone in the workspace with their role, invite state and role in
//! the open project. Admins invite by email (I), change roles (R, Shift+R) and archive
//! (Shift+Delete); anyone copies an invite (Shift+C). Who may do what comes from `domain`.
use std::collections::HashMap;

use domain::{
    FinanceDenied, MembershipStatus, ProjectId, ProjectRole, UserId, WorkspaceRole, can_invite,
    can_manage_member, can_set_project_role, finance_denied, invite_email, invitee_name,
};
use gpui_kit::{
    AnyElement, ClipboardItem, Entity, FocusHandle, FontWeight, Role, SharedString, Subscription,
    Window,
    component::input::{Input, InputEvent, InputState},
    div,
    prelude::*,
    px,
};
use protocol::Op;
use uuid::Uuid;

use super::{
    ArchivePerson, ChangeProjectRole, ChangeRole, CopyInvite, InvitePeople, OpenPeople,
    ToggleFinance, Workspace,
    panel::Aim,
    picker::{Choice, Picker, Value},
    sidebar::control,
};
use crate::theme;

pub(super) struct People {
    /// The screen itself, focused while no row can be, so its keys still work.
    focus: FocusHandle,
    rows: HashMap<UserId, FocusHandle>,
    invite: Option<Invite>,
}

/// The email field while an invite is typed.
struct Invite {
    input: Entity<InputState>,
    _events: Subscription,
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
        self.close_mine(window, cx);
        self.close_timesheet(window, cx);
        self.close_reports(window, cx);
        if self.people.is_none() {
            self.close_picker(window, cx);
            self.people = Some(People {
                focus: cx.focus_handle(),
                rows: HashMap::new(),
                invite: None,
            });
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
        if self.people.is_none() {
            self.open_people(window, cx);
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("name@company.com"));
        input.update(cx, |input, cx| input.focus(window, cx));
        let events = cx.subscribe_in(&input, window, |this, _, event, window, cx| {
            if let InputEvent::PressEnter { .. } = event {
                this.send_invite(window, cx);
            }
        });
        if let Some(people) = &mut self.people {
            people.invite = Some(Invite {
                input,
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
        let typed = invite.input.read(cx).value().to_string();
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
            name: invitee_name("", &email),
            email: email.clone(),
            role: WorkspaceRole::Member,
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

/// The People screen in place of the issues, when open.
pub(super) fn render(
    this: &mut Workspace,
    _: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    this.people.as_ref()?;
    let p = theme::palette(cx);
    let shown = this.people_shown();
    let project = this
        .selected
        .and_then(|id| this.engine.model().project(id).map(|p| p.name.clone()));
    let may_invite = this.may_invite();
    let zone = this.engine.model().time_zone().to_owned();
    let people = this.people.as_mut()?;
    let invite = people.invite.as_ref().map(|invite| invite.input.clone());
    let screen_focus = people.focus.clone();
    let alone = shown.len() < 2;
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
    let active = shown.iter().filter(|person| !person.archived).count();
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
            .flex_col()
            .gap_3()
            .p_4()
            .rounded(px(8.))
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .child(header(active, may_invite, &zone, &p))
            .when_some(invite, |screen, input| screen.child(invite_bar(&input, &p)))
            .child(
                div()
                    .id("people-rows")
                    .role(Role::List)
                    .aria_label("Members")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .children(rows)
                    .when(alone, |list| {
                        let text = if may_invite {
                            "Only you so far. Press I to invite someone by email."
                        } else {
                            "Only you so far."
                        };
                        list.child(
                            div()
                                .id("people-empty")
                                .role(Role::Label)
                                .aria_label(text)
                                .px_2()
                                .pt_3()
                                .text_color(p.text_muted)
                                .child(text),
                        )
                    }),
            )
            .into_any_element(),
    )
}

fn header(active: usize, may_invite: bool, zone: &str, p: &theme::Palette) -> impl IntoElement {
    let days = format!("Days count in {zone}");
    let hint = if may_invite {
        "I invite · R role · Shift+R project role · F finance · Shift+Delete archive · Shift+C copy \
         invite · Shift+Z time zone"
    } else {
        "Shift+C copies an invite"
    };
    div()
        .flex()
        .items_baseline()
        .gap_2()
        .child(
            div()
                .id("people-title")
                .role(Role::Heading)
                .aria_label("People")
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .child("People"),
        )
        .child(
            div()
                .text_color(p.text_muted)
                .child(format!("{active} active")),
        )
        .child(
            div()
                .id("people-zone")
                .role(Role::Label)
                .aria_label(days.clone())
                .text_color(p.text_faint)
                .child(days),
        )
        .child(div().flex_1())
        .child(
            div()
                .text_color(p.text_faint)
                .text_size(px(12.))
                .child(hint),
        )
}

fn invite_bar(input: &Entity<InputState>, p: &theme::Palette) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(div().text_color(p.text_muted).child("Invite by email"))
        .child(
            div()
                .w(px(320.))
                .child(Input::new(input).aria_label("Email")),
        )
        .child(
            div()
                .text_color(p.text_faint)
                .text_size(px(12.))
                .child("Enter invites as Member · Esc cancels"),
        )
}

fn row(
    person: &Person,
    project: Option<&str>,
    focus: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let user = person.user;
    let initial: SharedString = person
        .name
        .chars()
        .next()
        .map_or_else(String::new, |c| c.to_uppercase().collect())
        .into();
    let chip = |text: &'static str, color| {
        div()
            .px_1p5()
            .rounded(px(4.))
            .border_1()
            .border_color(p.border)
            .text_size(px(11.))
            .text_color(color)
            .child(text)
    };
    control(
        user.as_uuid(),
        Role::ListItem,
        person.label(project),
        focus,
        p,
    )
    .flex()
    .items_center()
    .gap_3()
    .px_2()
    .py_1p5()
    .when(person.archived, |row| row.opacity(0.6))
    .on_click(cx.listener(move |this, _, window, cx| this.focus_person(user, window, cx)))
    .child(
        div()
            .size(px(24.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(p.raised)
            .text_size(px(11.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(initial),
    )
    .child(
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(div().truncate().child(person.name.clone()))
            .child(
                div()
                    .truncate()
                    .text_size(px(12.))
                    .text_color(p.text_muted)
                    .child(person.email.clone()),
            ),
    )
    .when(person.invited, |row| {
        row.child(chip("Invited", p.accent_text))
    })
    .when(person.archived, |row| {
        row.child(chip("Archived", p.text_muted))
    })
    .when(person.finance, |row| {
        row.child(chip("Finance", p.text_muted))
    })
    .when_some(person.project_role.zip(project), |row, (role, project)| {
        row.child(
            div()
                .text_size(px(12.))
                .text_color(p.text_muted)
                .child(format!("{} in {project}", project_role_label(role))),
        )
    })
    .child(
        div()
            .w(px(64.))
            .flex_none()
            .text_size(px(12.))
            .child(role_label(person.role)),
    )
    .into_any_element()
}
